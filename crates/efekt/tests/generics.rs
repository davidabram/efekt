//! Contracts of functions with parameters, whose loops are counted for every possible argument.

#[path = "common/script.rs"]
mod script;

use std::rc::Rc;

use efekt::{Computation, Effect, Environment, effect, grade, service};
use pollster::block_on;
use script::{App, HasStore, Read, Store, Write, observe};

type ReadOnce = grade!(Read = exactly(1));

/// Returns the first argument that is not equal to what it reads.
#[effect(env = "env")]
#[requires(Store)]
#[effects(Read = between(1, 3))]
async fn first_difference<'a, 'b: 'a>(first: &'a [u32; 3], second: &'b u32) -> Result<&'a u32, ()> {
    for index in 0..3 {
        if env.store().read().await? != first[index] {
            return Ok(&first[index]);
        }
    }
    Ok(second)
}

/// Reads as often as there are items, but at most four times.
#[effect(env = "env")]
#[requires(Store)]
#[effects(Read = at_most(4))]
async fn add_all<I>(items: I) -> Result<Vec<I::Item>, ()>
where
    I: IntoIterator,
    I::Item: From<u32> + std::ops::Add<Output = I::Item>,
{
    let mut items = items.into_iter();
    let mut sums = Vec::new();
    for _ in 0..4 {
        let Some(item) = items.next() else { break };
        sums.push(item + I::Item::from(env.store().read().await?));
    }
    Ok(sums)
}

/// The number of iterations does not depend on the parameter.
#[effect(env = "env")]
#[requires(Store)]
#[effects(Read = exactly(2), Write = at_most(2))]
async fn read_twice<const N: usize, T: Default + Copy>(_: [T; N]) -> Result<[T; N], ()> {
    for _ in 0..2 {
        if let Ok(value) = env.store().read().await {
            let _ = env.store().write(value).await;
        }
    }
    Ok([T::default(); N])
}

#[test]
fn a_contract_applies_to_every_argument() {
    let numbers = [1, 1, 1];
    assert_eq!(observe!(first_difference(&numbers, &2)), (1..=3, 0..=0));
    let first = {
        let app = App::default();
        block_on(first_difference(&numbers, &2).run_with(&app))
    };
    assert_eq!(first, Ok(&2));

    assert_eq!(observe!(add_all([1_u64; 9])), (1..=4, 0..=0));
    assert_eq!(observe!(add_all(Some(1_i64))), (1..=1, 0..=0));
    assert_eq!(observe!(add_all(Vec::<u32>::new())), (0..=0, 0..=0));

    assert_eq!(observe!(read_twice([0_u8; 0])), (2..=2, 0..=2));
    assert_eq!(observe!(read_twice([(); 5])), (2..=2, 0..=2));
}

/// Runs an effect three times, whatever it is and wherever it runs.
#[effect(env = "env: R")]
#[effects(Read = exactly(3))]
async fn three_times<R: Clone, F, C>(create: F) -> Result<Vec<C::Output>, C::Error>
where
    F: Fn(usize) -> Effect<C>,
    C: Computation<R, Grade = ReadOnce>,
{
    let mut outputs = Vec::new();
    let mut error = None;
    for index in 0..3 {
        match env.provide_to(create(index)).await {
            Ok(output) => outputs.push(output),
            Err(failure) => error = Some(failure),
        }
    }
    error.map_or(Ok(outputs), Err)
}

#[effect(env = "env")]
#[requires(Store)]
#[effects(Read = exactly(1))]
async fn load(offset: usize) -> Result<usize, ()> {
    let value = env.store().read().await?;
    Ok(offset + value as usize)
}

#[effect(env = "env")]
#[requires(Store)]
#[effects(Read = exactly(6))]
async fn load_everything() -> Result<usize, ()> {
    let mut sum = 0;
    for _ in 0..2 {
        sum += three_times(load).await.map_or(0, |values| values.len());
    }
    Ok(sum)
}

#[test]
fn a_loop_can_repeat_an_effect_that_it_does_not_know() {
    assert_eq!(observe!(three_times(load)), (3..=3, 0..=0));
    assert_eq!(observe!(load_everything()), (6..=6, 0..=0));

    let offset = 5;
    let app = App::default();
    let program = three_times(|index| load(index + offset));
    assert_eq!(block_on(program.run_with(&app)), Ok(vec![6, 7, 8]));
}

struct Sample;

#[service]
trait Sensor {
    type Unit;

    #[emits(Sample)]
    async fn measure(&self) -> Result<Self::Unit, ()>;
}

struct Constant<T>(T);

impl<T: Clone> Sensor for Constant<T> {
    type Unit = T;

    async fn measure(&self) -> Result<T, ()> {
        std::future::ready(()).await;
        Ok(self.0.clone())
    }
}

#[derive(Environment)]
struct Laboratory<S> {
    #[provides(Sensor)]
    sensor: S,
}

/// Its result depends on the service.
#[effect(env = "env: R")]
#[requires(Sensor)]
#[effects(Sample = exactly(5))]
async fn measure_all<R>() -> Result<Vec<<R::Sensor as Sensor>::Unit>, ()>
where
    R: HasSensor,
{
    let mut units = Vec::new();
    for _ in 1..=5 {
        units.extend(env.sensor().measure().await);
    }
    Ok(units)
}

/// Neither the environment nor its service has to be [`Send`], [`Sync`], [`Clone`] or `'static`.
#[test]
fn any_environment_will_do() {
    let text = String::from("text");
    let borrowed = Laboratory {
        sensor: Constant(text.as_str()),
    };
    assert_eq!(
        block_on(measure_all().run_with(&borrowed)),
        Ok(vec!["text"; 5])
    );

    let local = Laboratory {
        sensor: Constant(Rc::new(1)),
    };
    let measured = block_on(measure_all().provide(local).run()).unwrap();
    assert!(measured.iter().all(|value| Rc::ptr_eq(value, &measured[0])));
    assert_eq!(Rc::strong_count(&measured[0]), 5);
}

#[test]
fn a_loop_does_not_change_whether_an_effect_is_send() {
    fn spawn<T: Send + 'static>(future: impl Future<Output = T> + Send + 'static) -> T {
        std::thread::spawn(|| block_on(future)).join().unwrap()
    }

    #[service(send)]
    trait Clock {
        #[emits(Sample)]
        async fn now(&self) -> u64 {
            42
        }
    }

    impl Clock for () {}

    #[derive(Environment)]
    struct Shared {
        #[provides(Clock)]
        clock: (),
    }

    #[effect]
    #[requires(Clock)]
    #[effects(Sample = at_most(3))]
    async fn wait<T: PartialOrd<u64>>(until: T) -> Result<bool, ()> {
        for _ in 0..3 {
            if until <= env.clock().now().await {
                return Ok(true);
            }
        }
        Ok(false)
    }

    assert_eq!(
        spawn(wait(42).provide(Shared { clock: () }).run()),
        Ok(true)
    );
    assert_eq!(
        spawn(wait(43).provide(Shared { clock: () }).run()),
        Ok(false)
    );
}
