//! Compares functions that store results in variables with the same `async fn`.
//!
//! The descriptions for the compiler must not change what a function does: the order in which values
//! are created, moved and dropped, what a function has done whenever it waits, and what happens if
//! nobody polls it again. None of the values can be copied.

use std::cell::{Cell, RefCell};
use std::future::poll_fn;
use std::pin::pin;
use std::task::{Context, Poll, Waker};

/// A value that records when it is dropped.
struct Guard(&'static str);

impl Guard {
    fn name(&self) -> &'static str {
        self.0
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        record(self.0);
    }
}

thread_local! {
    static EVENTS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    /// How often the operations have waited, and when that lasts forever.
    static WAITED: Cell<[usize; 2]> = const { Cell::new([0, usize::MAX]) };
}

fn record(event: &str) {
    EVENTS.with_borrow_mut(|events| events.push(event.to_owned()));
}

/// Waits once, or forever.
async fn wait() {
    let mut is_ready = false;
    poll_fn(|_| {
        let [count, last] = WAITED.get();
        if count == last {
            return Poll::Pending;
        }
        if is_ready {
            WAITED.set([count + 1, last]);
            return Poll::Ready(());
        }
        is_ready = true;
        Poll::Pending
    })
    .await;
}

async fn create(name: &'static str, is_ok: bool) -> Result<Guard, Guard> {
    record(&format!("create {name}"));
    let guard = Guard(name);
    wait().await;
    if is_ok { Ok(guard) } else { Err(guard) }
}

/// Polls a future until it is ready or has waited for the given number of times, and returns all events.
fn observe(future: impl Future<Output = Result<Guard, Guard>>, waits: usize) -> Vec<String> {
    WAITED.set([0, waits]);
    {
        let mut future = pin!(future);
        let mut context = Context::from_waker(Waker::noop());
        for _ in 0..100 {
            if let Poll::Ready(result) = future.as_mut().poll(&mut context) {
                record(if result.is_ok() { "success" } else { "error" });
                break;
            }
            record("wait");
        }
    }
    EVENTS.take()
}

/// Declares the same function as an `async fn` and as effects with each kind of contract.
macro_rules! declare {
    ($($name:ident $body:block)*) => {
        #[allow(clippy::all, clippy::pedantic, unused_must_use, reason = "unusual on purpose")]
        mod native {
            use super::{Guard, create, record};

            $(pub async fn $name() -> Result<Guard, Guard> $body)*
        }

        declare!(flat, #[effects(Create = unlimited)], $($name $body)*);
        declare!(by_outcome, #[effects(on_ok(Create = unlimited), on_err(Create = unlimited))], $($name $body)*);

        #[test]
        fn values_are_dropped_like_in_an_async_fn() {
            $(for waits in 0..10 {
                let expected = observe(native::$name(), waits);
                assert!(expected.len() > 2, "{expected:?}");
                assert_eq!(observe(flat::$name().run(), waits), expected, "{}", stringify!($name));
                assert_eq!(observe(by_outcome::$name().run(), waits), expected, "{}", stringify!($name));
            })*
        }
    };
    ($module:ident, #[$contract:meta], $($name:ident $body:block)*) => {
        #[allow(clippy::all, clippy::pedantic, unused_must_use, reason = "unusual on purpose")]
        mod $module {
            use efekt::{Computation, Effect, effect, grade};

            use super::{Guard, record};

            pub struct Create;

            fn create<R>(
                name: &'static str,
                is_ok: bool,
            ) -> Effect<impl Computation<R, Output = Guard, Error = Guard, Grade = grade!(Create = exactly(1))>> {
                Effect::from_async(async move || super::create(name, is_ok).await).assume_grade()
            }

            $(#[effect] #[$contract] pub async fn $name() -> Result<Guard, Guard> $body)*
        }
    };
}

declare! {
    forwarded {
        let result = create("result", true).await;
        create("other", true).await;
        result
    }
    ignored {
        let first = create("first", false).await;
        let _ignored = create("ignored", true).await;
        let _ = create("dropped", true).await;
        record("end");
        first
    }
    moved {
        let first = create("first", true).await;
        let second = { let inner = first; record("moved"); inner };
        let third = create("third", false).await;
        drop(third);
        second
    }
    moved_in_one_branch {
        let first = create("first", true).await;
        let second = create("second", false).await;
        if second.is_err() { drop(first); } else { return first; }
        create("third", true).await;
        second
    }
    borrowed {
        let result = create("result", false).await;
        let reference = &result;
        match reference { Ok(guard) | Err(guard) => record(guard.name()) }
        if let Err(guard) = reference { create("in a branch", true).await; record(guard.name()); }
        result
    }
    unwrapped {
        let first = create("first", true).await;
        let second = create("second", false).await;
        let first = first?;
        record(first.name());
        let second = second?;
        Ok(second)
    }
    taken_apart {
        let first = create("first", true).await;
        let second = create("second", true).await;
        let Ok(guard) = second else { return first; };
        record("else");
        match first { Ok(other) => { drop(guard); Err(other) } Err(_) => Ok(guard) }
    }
    shadowed {
        let result = create("first", true).await;
        let result = { let _outer = &result; create("second", true).await };
        record("shadowed");
        result.map(|guard| { record("map"); guard })
    }
    in_a_loop {
        let last = create("last", false).await;
        for name in ["one", "two"] {
            let result = create(name, name == "one").await;
            create("in the loop", true).await;
            if result.is_err() { return result; }
            record("next");
        }
        last
    }
}

/// An effect does nothing before it is polled.
#[test]
fn nothing_happens_before_the_first_poll() {
    drop(flat::forwarded::<()>());
    drop(by_outcome::forwarded().run());
    assert_eq!(EVENTS.take(), [""; 0]);
}
