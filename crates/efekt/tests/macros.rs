//! Runs effects whose services and environments come from the macros.

use std::cell::Cell;
use std::rc::Rc;

use efekt::{Computation, Effect, Environment, Provides, service};
use pollster::block_on;

#[service]
trait Counter {
    async fn next(&self) -> Result<u32, String>;
}

#[service(accessor = "sink")]
trait Output {
    async fn write(&self, value: u32) -> Result<(), String>;
}

#[derive(Default)]
struct LocalCounter(Rc<Cell<u32>>);

impl Counter for LocalCounter {
    async fn next(&self) -> Result<u32, String> {
        self.0.update(|value| value + 1);
        Ok(self.0.get())
    }
}

struct BrokenCounter;

impl Counter for BrokenCounter {
    async fn next(&self) -> Result<u32, String> {
        Err("broken".to_owned())
    }
}

#[derive(Default)]
struct Total(Cell<u32>);

impl Output for Total {
    async fn write(&self, value: u32) -> Result<(), String> {
        self.0.update(|total| total + value);
        Ok(())
    }
}

#[derive(Default, Environment)]
struct App<C, O> {
    #[provides(Counter)]
    counter: C,
    #[provides(Output)]
    output: O,
}

struct HandwrittenApp<C, O> {
    counter: C,
    output: O,
}

impl<C: Counter, O> Provides<CounterKey> for HandwrittenApp<C, O> {
    type Provided = C;

    fn provided(env: &Self) -> &C {
        &env.counter
    }
}

impl<C, O: Output> Provides<OutputKey> for HandwrittenApp<C, O> {
    type Provided = O;

    fn provided(env: &Self) -> &O {
        &env.output
    }
}

fn next<R: HasCounter>() -> Effect<impl Computation<R, Output = u32, Error = String>> {
    Effect::from_env(async |env: &R| env.counter().next().await)
}

fn write<R: HasOutput>(value: u32) -> Effect<impl Computation<R, Output = u32, Error = String>> {
    Effect::from_env(async move |env: &R| {
        env.sink().write(value).await?;
        Ok(value)
    })
}

fn copy<R: HasCounter + HasOutput>() -> Effect<impl Computation<R, Output = u32, Error = String>> {
    next().and_then(write).and_then(|_| next()).and_then(write)
}

fn is_same<T>(left: &T, right: &T) -> bool {
    std::ptr::eq(left, right)
}

#[test]
fn accessors_borrow_the_original_service_through_every_reference() {
    fn counter<R: HasCounter>(env: &R) -> *const R::Counter {
        env.counter()
    }

    let mut app = App::<LocalCounter, Total>::default();
    let expected: *const LocalCounter = &raw const app.counter;

    assert!(is_same(app.sink(), &app.output));
    assert_eq!(counter(&app), expected);
    assert_eq!(counter(&&app), expected);
    assert_eq!(counter(&&&app), expected);
    assert_eq!(counter(&&mut app), expected);
}

#[cfg(feature = "alloc")]
#[test]
fn shared_pointers_provide_the_same_services() {
    use std::sync::Arc;

    let local = Rc::new(App::<LocalCounter, Total>::default());
    assert!(is_same(local.counter(), &local.counter));
    assert_eq!(block_on(copy().run_with(Rc::clone(&local))), Ok(2));
    assert_eq!(local.output.0.get(), 3);

    let shared = Arc::new(App {
        counter: BrokenCounter,
        output: (),
    });
    assert!(is_same(shared.counter(), &shared.counter));
    assert_eq!(
        block_on(next().run_with(Arc::clone(&shared))),
        Err("broken".to_owned()),
    );
}

#[test]
fn effects_stay_lazy_and_leave_their_state_observable() {
    let app = App::<LocalCounter, Total>::default();

    let future = copy().run_with(&app);
    assert_eq!(app.counter.0.get(), 0);

    assert_eq!(block_on(future), Ok(2));
    assert_eq!(app.counter.0.get(), 2);
    assert_eq!(app.output.0.get(), 3);
}

#[test]
fn an_environment_can_be_mutably_borrowed_or_owned() {
    let mut app = App::<LocalCounter, Total>::default();

    assert_eq!(block_on(copy().run_with(&mut app)), Ok(2));
    app.output.0.set(0);
    assert_eq!(block_on(copy().run_with(&mut app)), Ok(4));
    assert_eq!(app.output.0.get(), 7);
    assert_eq!(block_on(copy().provide(app).run()), Ok(6));
}

#[test]
fn a_partial_environment_runs_what_it_provides() {
    let app = App {
        counter: LocalCounter::default(),
        output: (),
    };

    assert_eq!(block_on(next().run_with(&app)), Ok(1));
}

#[test]
fn a_service_can_be_substituted() {
    let app = App {
        counter: BrokenCounter,
        output: Total::default(),
    };

    assert_eq!(block_on(copy().run_with(&app)), Err("broken".to_owned()));
    assert_eq!(app.output.0.get(), 0);
}

#[test]
fn an_environment_from_the_macros_costs_the_same_as_a_handwritten_one() {
    let app = App::<LocalCounter, Total>::default();
    let handwritten = HandwrittenApp::<LocalCounter, Total> {
        counter: LocalCounter::default(),
        output: Total::default(),
    };

    assert_eq!(size_of_val(&app), size_of_val(&handwritten));
    assert_eq!(
        size_of_val(&copy().run_with(&app)),
        size_of_val(&copy().run_with(&handwritten)),
    );
    assert_eq!(block_on(copy().run_with(&handwritten)), Ok(2));
}

#[service]
trait Clock {
    fn now(&self) -> u64;
}

#[service]
trait PreciseClock: Clock {
    fn nanoseconds(&self) -> u64;
}

struct FixedClock(u64);

impl Clock for FixedClock {
    fn now(&self) -> u64 {
        self.0
    }
}

impl PreciseClock for FixedClock {
    fn nanoseconds(&self) -> u64 {
        self.0 * 1_000_000_000
    }
}

#[derive(Environment)]
struct Clocks<C> {
    #[provides(Clock)]
    clock: C,
}

impl<C: PreciseClock> Provides<PreciseClockKey> for Clocks<C> {
    type Provided = C;

    fn provided(env: &Self) -> &C {
        &env.clock
    }
}

#[test]
fn a_handwritten_implementation_can_provide_a_service_that_extends_another() {
    fn read<R: HasClock + HasPreciseClock>(env: R) -> (u64, u64) {
        (env.clock().now(), env.precise_clock().nanoseconds())
    }

    let clocks = Clocks {
        clock: FixedClock(7),
    };

    assert_eq!(read(&clocks), (7, 7_000_000_000));
}
