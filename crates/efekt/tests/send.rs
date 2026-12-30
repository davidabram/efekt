//! Checks that effects are `Send` when their parts are, and that other effects still run locally.

use std::cell::{Cell, RefCell};
use std::future::poll_fn;
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::task::Poll;

use efekt::{Computation, Effect};
use pollster::block_on;

#[derive(Debug, PartialEq)]
struct Failure(&'static str);

#[derive(Debug, PartialEq)]
struct Unique(u32);

fn assert_send<T: Send>(value: T) -> T {
    value
}

fn assert_static<T: 'static>(value: T) -> T {
    value
}

async fn yield_now() {
    let mut yielded = false;
    poll_fn(|cx| {
        if yielded {
            return Poll::Ready(());
        }
        yielded = true;
        cx.waker().wake_by_ref();
        Poll::Pending
    })
    .await;
}

fn run_send<A: Send, E: Send>(
    effect: Effect<impl Computation<(), Output = A, Error = E, Plan = impl Send> + Send>,
) -> Result<A, E> {
    block_on(assert_send(assert_send(effect).run()))
}

fn succeed<R>(
    value: u32,
) -> Effect<impl Computation<R, Output = u32, Error = Failure, Plan = impl Sized>> {
    Effect::succeed(value)
}

fn fail<R>() -> Effect<impl Computation<R, Output = u32, Error = Failure, Plan = impl Sized>> {
    Effect::fail(Failure("failed"))
}

trait HasCounter {
    fn counter(&self) -> &AtomicU32;
}

impl HasCounter for AtomicU32 {
    fn counter(&self) -> &AtomicU32 {
        self
    }
}

impl<T: HasCounter> HasCounter for &T {
    fn counter(&self) -> &AtomicU32 {
        T::counter(self)
    }
}

fn increment<R: HasCounter>(
    by: u32,
) -> Effect<impl Computation<R, Output = u32, Error = Failure, Plan = impl Sized>> {
    Effect::from_env(async move |env: &R| {
        yield_now().await;
        Ok(env.counter().fetch_add(by, Ordering::Relaxed) + by)
    })
}

macro_rules! nest {
    ($inner:ident) => {};
    ($inner:ident $outer:ident $($rest:ident)*) => {
        fn $outer<R: HasCounter>() -> Effect<impl Computation<R, Output = u32, Error = Failure>> {
            $inner().and_then(increment).map(|_| 1)
        }
        nest!($outer $($rest)*);
    };
}

fn nested_0<R: HasCounter>() -> Effect<impl Computation<R, Output = u32, Error = Failure>> {
    increment(1)
}

nest!(nested_0 nested_1 nested_2 nested_3 nested_4 nested_5 nested_6 nested_7 nested_8 nested_9
    nested_10 nested_11 nested_12 nested_13 nested_14 nested_15 nested_16);

#[test]
fn constructors_are_send() {
    assert_eq!(run_send(succeed(1)), Ok(1));
    assert_eq!(run_send(fail()), Err(Failure("failed")));
    assert_eq!(run_send(Effect::from_fn(|| Ok::<_, Failure>(1))), Ok(1));
    assert_eq!(
        run_send(Effect::from_async(async || {
            yield_now().await;
            Ok::<_, Failure>(1)
        })),
        Ok(1),
    );
    assert_eq!(
        run_send(Effect::from_env(async |(): &()| {
            yield_now().await;
            Ok::<_, Failure>(1)
        })),
        Ok(1),
    );
}

#[test]
fn combinators_are_send() {
    assert_eq!(run_send(succeed(1).map(|value| value + 1)), Ok(2));
    assert_eq!(run_send(fail().map_err(|error| error.0)), Err("failed"));
    assert_eq!(run_send(succeed(1).and_then(succeed)), Ok(1));
    assert_eq!(run_send(fail().or_else(|_| succeed(2))), Ok(2));
    assert_eq!(run_send(succeed(1).zip(succeed(2))), Ok((1, 2)));
    assert_eq!(run_send(increment(1).provide(AtomicU32::new(1))), Ok(2));
}

#[test]
fn borrowed_environments_are_send_without_being_static() {
    let counter = AtomicU32::new(0);

    let future = assert_send(increment(1).zip(increment(2)).run_with(&counter));

    assert_eq!(block_on(future), Ok((1, 3)));
    assert_eq!(counter.into_inner(), 3);
}

#[test]
fn owned_environments_are_send_and_static() {
    let program = increment(1).zip(increment(2)).provide(AtomicU32::new(0));

    let result = std::thread::spawn(move || block_on(assert_static(assert_send(program.run()))));

    assert_eq!(result.join().unwrap(), Ok((1, 3)));
}

#[test]
fn deeply_nested_functions_are_send() {
    let counter = AtomicU32::new(0);

    assert_eq!(block_on(assert_send(nested_16().run_with(&counter))), Ok(1));
    assert_eq!(counter.into_inner(), 17);
}

#[test]
fn an_environment_that_is_not_lent_need_not_be_sync() {
    let program = succeed(1).and_then(succeed);

    assert_eq!(block_on(assert_send(program.run_with(Cell::new(0)))), Ok(1));
}

#[test]
fn local_values_that_do_not_cross_a_suspension_do_not_matter() {
    let program = Effect::from_async(async || {
        let value = *Rc::new(1);
        yield_now().await;
        Ok::<_, Failure>(value)
    });

    assert_eq!(run_send(program), Ok(1));
}

#[test]
fn outputs_need_not_be_clone() {
    let program = Effect::succeed(Unique(1)).zip(Effect::succeed::<_, _, Failure>(Unique(2)));

    assert_eq!(run_send(program), Ok((Unique(1), Unique(2))));
}

#[test]
fn local_effects_compose_with_every_combinator() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let record = |entry: u32| {
        Effect::from_env(async move |log: &Rc<RefCell<Vec<u32>>>| {
            let log = Rc::clone(log);
            yield_now().await;
            log.borrow_mut().push(entry);
            Ok::<_, Rc<str>>(Rc::new(entry))
        })
    };

    let program = record(1)
        .and_then(|first| record(*first + 1))
        .zip(record(3))
        .and_then(|_| Effect::fail::<_, Rc<u32>, _>(Rc::from("stop")))
        .map(|value| *value)
        .or_else(|error: Rc<str>| Effect::succeed(u32::try_from(error.len()).unwrap()))
        .map_err(|error: Rc<str>| error);

    assert_eq!(block_on(program.provide(Rc::clone(&log)).run()), Ok(4));
    assert_eq!(*log.borrow(), [1, 2, 3]);
}

#[test]
fn local_effects_can_borrow_local_state() {
    let total = Cell::new(1);
    let program = Effect::from_async(async || {
        yield_now().await;
        total.set(total.get() + 1);
        Ok::<_, Failure>(&total)
    });

    assert_eq!(block_on(program.run()).map(Cell::get), Ok(2));
}

#[test]
fn effects_can_move_to_another_thread() {
    let program = Effect::from_env(async |env: &Unique| Ok::<_, Failure>(env.0)).provide(Unique(1));

    let result = std::thread::spawn(move || block_on(program.run())).join();

    assert_eq!(result.unwrap(), Ok(1));
}
