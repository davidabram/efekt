//! Stores results whose values can move to another thread but not be shared, or neither of both.
//!
//! What the compiler checks about a variable must not require more from its value than the function
//! itself does. The services have other names than usual, which does not matter either.

use std::cell::Cell;
use std::pin::pin;
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::task::{Context, Poll, Waker};

use efekt::{Environment, effect};
use storage::{Cells as Numbers, HasCells as HasNumbers, Take as Fetch};

mod storage {
    use std::cell::Cell;
    use std::rc::Rc;

    use efekt::service;

    pub struct Take;

    #[service(accessor = "numbers")]
    pub trait Cells {
        #[emits(Take)]
        async fn take(&self) -> Result<Cell<u32>, u8>;
    }

    #[service]
    pub trait Local {
        #[emits(Take)]
        async fn share(&self) -> Result<Rc<Cell<u32>>, u8>;
    }
}

/// Counts down from its value, and fails after that.
struct Counter(AtomicU32);

impl Counter {
    fn next(&self) -> Result<Cell<u32>, u8> {
        let next = |value: u32| value.checked_sub(1);
        let value = self
            .0
            .try_update(Ordering::Relaxed, Ordering::Relaxed, next);
        value.map(Cell::new).map_err(|_| 0)
    }
}

impl Numbers for Counter {
    async fn take(&self) -> Result<Cell<u32>, u8> {
        self.next()
    }
}

impl storage::Local for Counter {
    async fn share(&self) -> Result<Rc<Cell<u32>>, u8> {
        self.next().map(Rc::new)
    }
}

#[derive(Environment)]
struct App {
    #[provides(Numbers, storage::Local)]
    counter: Counter,
}

#[effect]
#[requires(Numbers)]
#[effects(on_ok(Fetch = exactly(2)), on_err(Fetch = between(1, 2)))]
async fn sum() -> Result<Cell<u32>, u8> {
    let first = env.numbers().take().await;
    if first.is_err() {
        return first;
    }
    let second = env.numbers().take().await?;
    let first = first?;
    Ok(Cell::new(first.get() + second.get()))
}

#[effect]
#[requires(storage::Local)]
#[effects(on_ok(storage::Take = exactly(2)), on_err(storage::Take = between(1, 2)))]
async fn local_sum() -> Result<Rc<Cell<u32>>, u8> {
    let first = env.local().share().await;
    let Ok(first) = &first else {
        return first;
    };
    let second = env.local().share().await;
    if let Ok(second) = &second {
        second.set(first.get() + second.get());
    }
    second
}

fn run<T>(future: impl Future<Output = T>) -> T {
    let future = pin!(future);
    match future.poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(value) => value,
        Poll::Pending => unreachable!("nothing in this test waits"),
    }
}

fn app(count: u32) -> App {
    App {
        counter: Counter(AtomicU32::new(count)),
    }
}

/// The environment is owned, because a reference to it could not move to another thread.
#[test]
fn a_function_that_stores_a_cell_is_send() {
    fn assert_send<T: Send>(value: T) -> T {
        value
    }

    let sums = [2, 1, 0].map(|count| run(assert_send(sum().run_with(app(count)))));
    assert_eq!(sums, [Ok(Cell::new(3)), Err(0), Err(0)]);
}

#[test]
fn a_function_stores_values_that_stay_on_their_thread() {
    let sums = [2, 1, 0].map(|count| run(local_sum().run_with(&app(count))));
    assert_eq!(sums, [Ok(Rc::new(Cell::new(3))), Err(0), Err(0)]);
}
