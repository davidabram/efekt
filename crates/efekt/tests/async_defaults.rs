//! Compares default methods of `#[service(send)]` with the `async fn` that they are written as.

use std::error::Error;
use std::fmt::{self, Display};
use std::future::pending;
use std::pin::{Pin, pin};
use std::sync::{Arc, Mutex, MutexGuard};
use std::task::{Context, Waker};

use efekt::service;
use pollster::block_on;

#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<&'static str>>>);

impl Log {
    fn guard(&self, name: &'static str) -> Guard {
        Guard {
            name,
            log: self.clone(),
        }
    }

    fn take(&self) -> Vec<&'static str> {
        std::mem::take(&mut self.0.lock().unwrap())
    }
}

/// Records its name when it is dropped.
struct Guard {
    name: &'static str,
    log: Log,
}

impl Drop for Guard {
    fn drop(&mut self) {
        self.log.0.lock().unwrap().push(self.name);
    }
}

struct Token {
    guard: Guard,
    _field: Guard,
}

impl Token {
    fn new(log: &Log) -> Self {
        Self {
            guard: log.guard("self"),
            _field: log.guard("self.field"),
        }
    }

    fn other(log: &Log) -> Self {
        Self {
            guard: log.guard("other"),
            _field: log.guard("other.field"),
        }
    }
}

/// What was dropped at each stage in the life of a future.
#[derive(Debug, PartialEq)]
struct Drops {
    constructed: Vec<&'static str>,
    dropped_unpolled: Vec<&'static str>,
    completed: Vec<&'static str>,
    suspended: Vec<&'static str>,
    dropped_suspended: Vec<&'static str>,
}

/// Observes the futures of a method whose argument decides whether it suspends forever.
fn observe<F: Future<Output = ()>>(log: &Log, call: impl Fn(bool) -> F) -> Drops {
    let future = call(false);
    let constructed = log.take();
    drop(future);
    let dropped_unpolled = log.take();

    block_on(call(false));
    let completed = log.take();

    let suspended = {
        let mut future = pin!(call(true));
        let mut context = Context::from_waker(Waker::noop());
        assert!(future.as_mut().poll(&mut context).is_pending());
        log.take()
    };
    let dropped_suspended = log.take();

    Drops {
        constructed,
        dropped_unpolled,
        completed,
        suspended,
        dropped_suspended,
    }
}

macro_rules! declare_receivers {
    ($(#[$attribute:meta])* $service:ident) => {
        $(#[$attribute])*
        trait $service: Sized + Send {
            fn guard(&self, name: &'static str) -> Guard;

            async fn unused(self, suspend: bool) {
                if suspend {
                    pending::<()>().await;
                }
            }

            async fn used(self, suspend: bool) {
                let _local = self.guard("local");
                if suspend {
                    pending::<()>().await;
                }
            }

            async fn moved(self, suspend: bool) {
                let _local = self.guard("local");
                drop(self);
                if suspend {
                    pending::<()>().await;
                }
            }

            async fn replaced(mut self, other: Self, suspend: bool) {
                let _local = self.guard("local");
                self = other;
                let _replaced = self.guard("replaced");
                if suspend {
                    pending::<()>().await;
                }
            }

            async fn shared(self: Arc<Self>, suspend: bool) {
                if suspend {
                    pending::<()>().await;
                }
            }

            async fn with_arguments(
                self,
                first: Guard,
                _: Guard,
                (left, _): (Guard, Guard),
                _last: Guard,
                suspend: bool,
            ) {
                let _local = self.guard("local");
                if suspend {
                    pending::<()>().await;
                }
                assert_eq!((first.name, left.name), ("first", "left"));
            }

            async fn borrowed(&self, _argument: Guard, suspend: bool) {
                let _local = self.guard("local");
                if suspend {
                    pending::<()>().await;
                }
            }

            async fn borrowed_unused(&self, _argument: Guard, suspend: bool) {
                if suspend {
                    pending::<()>().await;
                }
            }

            async fn borrowed_mutably(&mut self, other: Self) {
                *self = other;
            }
        }

        impl $service for Token {
            fn guard(&self, name: &'static str) -> Guard {
                self.guard.log.guard(name)
            }
        }
    };
}

declare_receivers!(
    #[service(send)]
    Generated
);
declare_receivers!(
    #[allow(async_fn_in_trait)]
    Native
);

/// Observes a method of both traits, which must behave alike.
macro_rules! observe_both {
    (|$log:ident, $suspend:ident| $trait:ident::$method:ident($($argument:expr),*)) => {{
        let $log = &Log::default();
        let native = observe($log, |$suspend| Native::$method($($argument),*));
        let $log = &Log::default();
        let generated = observe($log, |$suspend| $trait::$method($($argument),*));
        assert_eq!(generated, native);
        generated
    }};
}

const NOTHING: [&str; 0] = [];
const SELF: [&str; 2] = ["self", "self.field"];

#[test]
fn an_unused_receiver_lives_as_long_as_the_future() {
    let drops = observe_both!(|log, suspend| Generated::unused(Token::new(log), suspend));

    assert_eq!(
        drops,
        Drops {
            constructed: vec![],
            dropped_unpolled: SELF.to_vec(),
            completed: SELF.to_vec(),
            suspended: vec![],
            dropped_suspended: SELF.to_vec(),
        },
    );
}

#[test]
fn a_used_receiver_outlives_the_body() {
    let drops = observe_both!(|log, suspend| Generated::used(Token::new(log), suspend));

    assert!(drops.constructed.is_empty() && drops.suspended.is_empty());
    assert_eq!(drops.dropped_unpolled, SELF);
    assert_eq!(drops.completed, ["local", "self", "self.field"]);
    assert_eq!(drops.dropped_suspended, drops.completed);
}

#[test]
fn a_body_can_move_or_replace_its_receiver() {
    let moved = observe_both!(|log, suspend| Generated::moved(Token::new(log), suspend));
    assert_eq!(moved.completed, ["self", "self.field", "local"]);
    assert_eq!(moved.suspended, SELF);
    assert_eq!(moved.dropped_suspended, ["local"]);

    let replaced = observe_both!(|log, suspend| Generated::replaced(
        Token::new(log),
        Token::other(log),
        suspend
    ));
    assert_eq!(replaced.suspended, SELF);
    assert_eq!(
        replaced.dropped_suspended,
        ["replaced", "local", "other", "other.field"],
    );
}

#[test]
fn a_typed_receiver_lives_as_long_as_the_future() {
    let drops = observe_both!(|log, suspend| Generated::shared(Arc::new(Token::new(log)), suspend));

    assert!(drops.constructed.is_empty() && drops.suspended.is_empty());
    assert_eq!(drops.dropped_unpolled, SELF);
    assert_eq!(drops.completed, SELF);
    assert_eq!(drops.dropped_suspended, SELF);
}

#[test]
fn the_receiver_is_dropped_in_order_with_the_arguments() {
    let drops = observe_both!(|log, suspend| Generated::with_arguments(
        Token::new(log),
        log.guard("first"),
        log.guard("ignored"),
        (log.guard("left"), log.guard("right")),
        log.guard("last"),
        suspend
    ));

    assert!(drops.constructed.is_empty() && drops.suspended.is_empty());
    assert_eq!(
        drops.dropped_unpolled,
        [
            "self",
            "self.field",
            "first",
            "ignored",
            "left",
            "right",
            "last"
        ],
    );
    assert_eq!(
        drops.completed,
        [
            "local",
            "last",
            "left",
            "right",
            "ignored",
            "first",
            "self",
            "self.field"
        ],
    );
    assert_eq!(drops.dropped_suspended, drops.completed);
}

#[test]
fn a_borrowed_receiver_outlives_the_future() {
    let owners = Log::default();
    let token = Token::new(&owners);

    let used =
        observe_both!(|log, suspend| Generated::borrowed(&token, log.guard("argument"), suspend));
    assert_eq!(used.dropped_unpolled, ["argument"]);
    assert_eq!(used.completed, ["argument"]);

    let unused = observe_both!(|log, suspend| Generated::borrowed_unused(
        &token,
        log.guard("argument"),
        suspend
    ));
    assert_eq!(unused, used);

    assert_eq!(owners.take(), ["local"; 4]);
    drop(token);
    assert_eq!(owners.take(), SELF);
}

#[test]
fn a_mutably_borrowed_receiver_can_change() {
    macro_rules! check {
        ($service:ident) => {
            let log = Log::default();
            let mut token = Token::new(&log);

            let future = $service::borrowed_mutably(&mut token, Token::other(&log));
            assert_eq!(log.take(), NOTHING);

            block_on(future);
            assert_eq!(log.take(), SELF);

            drop(token);
            assert_eq!(log.take(), ["other", "other.field"]);
        };
    }

    check!(Native);
    check!(Generated);
}

#[service(send)]
trait Consume: Sized {
    async fn consume(self) {}
}

impl Consume for Guard {}

#[test]
fn a_method_that_owns_its_receiver_needs_no_bound_on_the_trait() {
    fn consume(service: impl Consume + Send) -> impl Future<Output = ()> + Send {
        service.consume()
    }

    let log = Log::default();

    let future = consume(log.guard("self"));
    assert_eq!(log.take(), NOTHING);

    drop(future);
    assert_eq!(log.take(), ["self"]);

    block_on(log.guard("self").consume());
    assert_eq!(log.take(), ["self"]);
}

#[service(send)]
trait Borrow {
    fn value(&self) -> u8;

    async fn borrowed(&self) -> u8 {
        self.value()
    }

    async fn pinned(self: Pin<&Self>) -> u8 {
        self.value()
    }

    async fn pinned_mutably(self: Pin<&mut Self>) {}

    #[expect(clippy::redundant_allocation)]
    async fn counted(self: Arc<&Self>) -> u8 {
        self.value()
    }

    #[expect(clippy::redundant_allocation)]
    async fn counted_unused(self: Arc<&Self>) {}
}

struct SyncOnly(Option<MutexGuard<'static, ()>>);

impl Borrow for SyncOnly {
    fn value(&self) -> u8 {
        u8::from(self.0.is_none())
    }
}

#[test]
fn a_method_that_borrows_its_receiver_does_not_require_a_send_service() {
    let mut service = SyncOnly(None);

    assert_eq!(block_on(service.borrowed()), 1);
    assert_eq!(block_on(Pin::new(&service).pinned()), 1);
    assert_eq!(block_on(Arc::new(&service).counted()), 1);

    let shared = Arc::new(&service);
    let future = Arc::clone(&shared).counted_unused();
    assert_eq!(Arc::strong_count(&shared), 2);
    drop(future);
    assert_eq!(Arc::strong_count(&shared), 1);

    block_on(Pin::new(&mut service).pinned_mutably());
}

macro_rules! declare_conditional_parameters {
    ($(#[$attribute:meta])* $service:ident) => {
        $(#[$attribute])*
        trait $service: Sized + Send {
            async fn conditional(
                self,
                #[cfg(all())] first: Guard,
                #[cfg(any())] absent: Guard,
                #[cfg(all())] _: Guard,
                #[cfg(any())] _: Guard,
                #[cfg_attr(all(), cfg(all()))] (left, _): (Guard, Guard),
                #[cfg_attr(all(), cfg(any()))] (absent, _): (Guard, Guard),
                #[cfg(not(any()))] _last: Guard,
                suspend: bool,
            ) {
                if suspend {
                    pending::<()>().await;
                }
                assert_eq!((first.name, left.name), ("first", "left"));
            }
        }

        impl $service for Token {}
    };
}

declare_conditional_parameters!(
    #[service(send)]
    GeneratedConditional
);
declare_conditional_parameters!(
    #[allow(async_fn_in_trait)]
    NativeConditional
);

#[test]
fn enabled_parameters_are_dropped_like_unconditional_ones() {
    macro_rules! observe_conditional {
        ($service:ident) => {{
            let log = &Log::default();
            observe(log, |suspend| {
                $service::conditional(
                    Token::new(log),
                    log.guard("first"),
                    log.guard("ignored"),
                    (log.guard("left"), log.guard("right")),
                    log.guard("last"),
                    suspend,
                )
            })
        }};
    }

    let drops = observe_conditional!(GeneratedConditional);
    assert_eq!(drops, observe_conditional!(NativeConditional));

    assert!(drops.constructed.is_empty() && drops.suspended.is_empty());
    assert_eq!(
        drops.completed,
        [
            "last",
            "left",
            "right",
            "ignored",
            "first",
            "self",
            "self.field"
        ],
    );
    assert_eq!(drops.dropped_suspended, drops.completed);
}

#[service(send)]
trait SimilarNames {
    async fn similar(&self, __parameter2: Guard, _: Guard, suspend: bool) {
        assert_eq!(__parameter2.name, "first");
        if suspend {
            pending::<()>().await;
        }
    }
}

impl SimilarNames for () {}

#[test]
fn a_parameter_can_have_the_name_of_a_generated_one() {
    let log = &Log::default();

    let drops = observe(log, |suspend| {
        ().similar(log.guard("first"), log.guard("second"), suspend)
    });

    assert!(drops.constructed.is_empty() && drops.suspended.is_empty());
    assert_eq!(drops.dropped_unpolled, ["first", "second"]);
    assert_eq!(drops.completed, ["second", "first"]);
    assert_eq!(drops.dropped_suspended, drops.completed);
}

#[service(send)]
trait Describe {
    async fn describe(&self, id: u64) -> Result<Box<dyn Display + Send>, Box<dyn Error + Send>> {
        if id == 0 {
            return Err(Box::new(fmt::Error));
        }
        if id == 1 {
            return Ok(Box::new("one"));
        }
        Ok(Box::new(id))
    }
}

impl Describe for () {}

#[test]
fn returned_values_are_coerced_like_in_an_async_fn() {
    let describe = |id| block_on(().describe(id)).map(|description| description.to_string());

    assert!(describe(0).is_err());
    assert_eq!(describe(1).unwrap(), "one");
    assert_eq!(describe(2).unwrap(), "2");
}
