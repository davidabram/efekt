//! Checks when a default method of `#[service(send)]` requires a service that is `Send`.

use std::future::poll_fn;
use std::mem;
use std::pin::{Pin, pin};
use std::rc::Rc;
use std::sync::MutexGuard;
use std::task::{Context, Poll, Waker};
use std::thread;

use efekt::service;
use pollster::block_on;

#[service(send)]
trait Store {
    fn value(&self) -> u32;

    fn set(&mut self, value: u32);

    async fn read(&self) -> u32 {
        self.value()
    }

    async fn clear(&mut self)
    where
        Self: Send,
    {
        self.set(0);
    }

    async fn replace(&mut self, other: Self) -> u32
    where
        Self: Sized + Send,
    {
        *self = other;
        self.value()
    }

    async fn increment_later(&mut self) -> u32
    where
        Self: Send,
    {
        let value = self.value();
        yield_once().await;
        self.set(value + 1);
        self.value()
    }

    #[expect(clippy::needless_arbitrary_self_type)]
    async fn clear_typed(self: &mut Self)
    where
        Self: Send,
    {
        self.set(0);
    }

    async fn clear_pinned(self: Pin<&mut Self>)
    where
        Self: Unpin + Send,
    {
        self.get_mut().set(0);
    }

    async fn add_all<I: IntoIterator<Item = u32> + Send>(&mut self, values: I) -> u32
    where
        I::IntoIter: Send,
        Self: Send,
    {
        for value in values {
            yield_once().await;
            self.set(self.value() + value);
        }
        self.value()
    }

    async fn unused(&mut self) -> u32 {
        1
    }

    #[expect(clippy::needless_arbitrary_self_type)]
    async fn unused_typed(self: &mut Self) -> u32 {
        2
    }

    async fn unused_pinned(self: Pin<&mut Self>) -> u32 {
        3
    }
}

/// Suspends once, so that everything used afterwards has to be stored in the future.
fn yield_once() -> impl Future<Output = ()> + Send {
    let mut yielded = false;
    poll_fn(move |context| {
        if mem::replace(&mut yielded, true) {
            return Poll::Ready(());
        }
        context.waker().wake_by_ref();
        Poll::Pending
    })
}

#[derive(Debug, PartialEq)]
struct Memory(u32);

impl Store for Memory {
    fn value(&self) -> u32 {
        self.0
    }

    fn set(&mut self, value: u32) {
        self.0 = value;
    }
}

/// Is `Sync` but never `Send`.
struct SyncOnly(u32, Option<MutexGuard<'static, ()>>);

impl Store for SyncOnly {
    fn value(&self) -> u32 {
        self.0
    }

    fn set(&mut self, value: u32) {
        self.0 = value;
    }
}

fn run_on_another_thread<T: Send>(future: impl Future<Output = T> + Send) -> T {
    thread::scope(|scope| scope.spawn(|| block_on(future)).join().unwrap())
}

#[test]
fn a_method_with_a_bound_can_change_the_service() {
    let mut store = Memory(1);
    run_on_another_thread(store.clear());
    assert_eq!(store, Memory(0));

    assert_eq!(run_on_another_thread(store.replace(Memory(2))), 2);
    assert_eq!(store, Memory(2));

    run_on_another_thread(store.clear_typed());
    assert_eq!(store, Memory(0));

    store.set(3);
    run_on_another_thread(Pin::new(&mut store).clear_pinned());
    assert_eq!(store, Memory(0));

    assert_eq!(run_on_another_thread(store.add_all([1, 2, 3])), 6);
    assert_eq!(store, Memory(6));
}

#[test]
fn a_suspended_future_can_move_to_another_thread_and_change_the_service() {
    let mut store = Memory(1);
    {
        let mut future = pin!(store.increment_later());
        let mut context = Context::from_waker(Waker::noop());
        assert!(future.as_mut().poll(&mut context).is_pending());
        assert_eq!(run_on_another_thread(future), 2);
    }
    assert_eq!(store, Memory(2));
}

#[test]
fn a_bound_on_a_method_does_not_restrict_the_other_methods() {
    fn read<S: Store>(store: &S) -> impl Future<Output = u32> + Send {
        store.read()
    }

    fn unused<S: Store>(store: &mut S) -> impl Future<Output = u32> + Send {
        store.unused()
    }

    let mut store = SyncOnly(4, None);
    store.set(5);
    assert!(store.1.is_none());

    assert_eq!(run_on_another_thread(read(&store)), 5);
    assert_eq!(run_on_another_thread(unused(&mut store)), 1);
    assert_eq!(run_on_another_thread(store.unused_typed()), 2);
    let pinned = Pin::new(&mut store).unused_pinned();
    assert_eq!(run_on_another_thread(pinned), 3);
}

#[service]
trait LocalStore {
    fn set(&mut self, value: u32);

    async fn clear(&mut self) {
        yield_once().await;
        self.set(0);
    }
}

struct Shared(Rc<u32>);

impl LocalStore for Shared {
    fn set(&mut self, value: u32) {
        self.0 = Rc::new(value);
    }
}

#[test]
fn a_local_service_needs_no_bound() {
    let mut store = Shared(Rc::new(1));

    block_on(store.clear());

    assert_eq!(*store.0, 0);
}
