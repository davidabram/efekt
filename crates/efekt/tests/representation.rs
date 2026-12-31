//! Checks how much memory effects need, relative to other programs instead of exact sizes.
//!
//! The effects nest at most ten levels, because full debug information takes long to generate for
//! more. The `scaling` example measures deeper programs.

use std::convert::identity;
use std::process::Command;
use std::thread;

use efekt::{Computation, Effect, Environment, effect, grade, service, untracked};
use pollster::block_on;

const KIBIBYTE: usize = 1024;

/// Names the program that a subprocess executes.
const CHILD: &str = "EFEKT_REPRESENTATION_CHILD";

/// Measures the type of a value without creating the value, which might not fit on the stack.
fn size_of_result<T>(_: impl FnOnce() -> T) -> usize {
    size_of::<T>()
}

#[effect]
async fn number() -> Result<u64, u64> {
    Ok(1)
}

#[effect(env = "env: R")]
async fn wrap<R: Copy>(
    operation: Effect<impl Computation<R, Output = u64, Error = u64>>,
) -> Result<u64, u64> {
    Ok(operation.run_with(*env).await? + 1)
}

fn wrap_by_hand<R: Copy>(
    operation: Effect<impl Computation<R, Output = u64, Error = u64>>,
) -> Effect<impl Computation<R, Output = u64, Error = u64, Plan = impl Sized>> {
    Effect::from_env(async move |env: &R| Ok(operation.run_with(*env).await? + 1))
}

macro_rules! nest {
    ($wrap:ident) => { number() };
    ($wrap:ident $level:tt $($rest:tt)*) => { $wrap(nest!($wrap $($rest)*)) };
}

macro_rules! at_growing_depths {
    ($measure:ident, $wrap:ident) => {
        [
            $measure(|| nest!($wrap 1 2)),
            $measure(|| nest!($wrap 1 2 3 4)),
            $measure(|| nest!($wrap 1 2 3 4 5 6 7 8)),
        ]
    };
}

fn size_of_effect<C: Computation<()>>(_: impl FnOnce() -> Effect<C>) -> usize {
    size_of::<Effect<C>>()
}

fn size_of_future<C: Computation<()>>(create: impl FnOnce() -> Effect<C>) -> usize {
    size_of_result(|| create().run())
}

fn assert_linear(sizes: [usize; 3]) {
    let [shallow, middle, deep] = sizes;
    assert!(deep - middle <= 2 * (middle - shallow), "{sizes:?}");
    assert!(deep < KIBIBYTE, "{sizes:?}");
}

#[test]
fn an_effect_only_contains_what_it_captures() {
    let sizes = at_growing_depths!(size_of_effect, wrap);
    assert_eq!(sizes, [size_of_effect(number); 3]);

    let sizes = at_growing_depths!(size_of_effect, wrap_by_hand);
    assert_eq!(sizes, [size_of_effect(number); 3]);

    let payload = [0_u8; KIBIBYTE];
    let effect = Effect::from_env(async move |(): &()| {
        std::future::ready(()).await;
        Ok::<_, ()>(payload.len())
    });
    assert_eq!(size_of_val(&effect), KIBIBYTE);
}

#[test]
fn futures_grow_linearly_when_effects_are_passed_to_effects() {
    assert_linear(at_growing_depths!(size_of_future, wrap));
    assert_linear(at_growing_depths!(size_of_future, wrap_by_hand));
}

#[test]
fn an_effectful_function_needs_no_more_than_an_async_fn_with_the_environment() {
    async fn native_load(env: &u64, payload: [u8; 100]) -> Result<u64, u64> {
        std::future::ready(()).await;
        Ok(*env + u64::from(payload[0]))
    }

    async fn native_sum(env: &u64) -> Result<u64, u64> {
        let first = native_load(env, [1; 100]).await?;
        Ok(first + native_load(env, [2; 100]).await?)
    }

    #[effect(env = "env: R")]
    async fn load<R: AsRef<u64>>(payload: [u8; 100]) -> Result<u64, u64> {
        std::future::ready(()).await;
        Ok(*env.as_ref() + u64::from(payload[0]))
    }

    #[effect(env = "env: R")]
    async fn sum<R: AsRef<u64>>() -> Result<u64, u64> {
        let first = load([1; 100]).await?;
        Ok(first + load([2; 100]).await?)
    }

    let env = Box::new(3);
    let pointers = size_of::<[usize; 2]>();
    let native = size_of_val(&native_load(&env, [1; 100]));
    assert!(size_of_val(&load([1; 100]).run_with(&env)) <= native + pointers);
    let native = size_of_val(&native_sum(&env));
    assert!(size_of_val(&sum().run_with(&env)) <= native + pointers);
    assert_eq!(block_on(sum().run_with(&env)), block_on(native_sum(&env)));
}

#[test]
fn a_contract_costs_one_reference_for_each_service() {
    struct Read;

    #[service]
    trait Numbers {
        #[emits(Read)]
        async fn read(&self, index: u64) -> Result<u64, u64>;
    }

    impl Numbers for u64 {
        async fn read(&self, index: u64) -> Result<u64, u64> {
            std::future::ready(Ok(*self + index)).await
        }
    }

    #[derive(Environment)]
    struct App {
        #[provides(Numbers)]
        numbers: u64,
    }

    #[effect]
    #[requires(Numbers)]
    async fn load(index: u64) -> Result<u64, u64> {
        env.numbers().read(index).await
    }

    #[effect]
    #[requires(Numbers)]
    async fn sum() -> Result<u64, u64> {
        std::future::ready(()).await;
        Ok(load(1).await? + load(2).await? + env.numbers().read(3).await?)
    }

    #[effect]
    #[requires(Numbers)]
    #[effects(Read = exactly(1))]
    async fn graded_load(index: u64) -> Result<u64, u64> {
        env.numbers().read(index).await
    }

    #[effect]
    #[requires(Numbers)]
    #[effects(Read = between(1, 3))]
    async fn graded_sum() -> Result<u64, u64> {
        untracked(std::future::ready(())).await;
        Ok(graded_load(1).await? + graded_load(2).await? + env.numbers().read(3).await?)
    }

    let app = &App { numbers: 1 };
    let pointer = size_of::<usize>();
    assert_eq!(
        size_of_effect(|| graded_load(1).provide(app)),
        size_of_effect(|| load(1).provide(app))
    );
    assert!(
        size_of_val(&graded_load(1).run_with(app)) <= size_of_val(&load(1).run_with(app)) + pointer
    );
    assert!(
        size_of_val(&graded_sum().run_with(app)) <= size_of_val(&sum().run_with(app)) + 2 * pointer
    );
    assert_eq!(
        block_on(graded_sum().run_with(app)),
        block_on(sum().run_with(app))
    );
}

#[test]
fn a_contract_for_each_outcome_costs_nothing() {
    struct Read;
    struct Write;

    #[service]
    trait Numbers {
        #[emits(Read)]
        async fn read(&self, index: u64) -> Result<u64, u64>;

        #[emits(Write)]
        async fn write(&self, value: u64) -> Result<(), u64>;
    }

    impl Numbers for u64 {
        async fn read(&self, index: u64) -> Result<u64, u64> {
            std::future::ready(Ok(*self + index)).await
        }

        async fn write(&self, value: u64) -> Result<(), u64> {
            std::future::ready(if value == 9 { Err(value) } else { Ok(()) }).await
        }
    }

    #[derive(Environment)]
    struct App {
        #[provides(Numbers)]
        numbers: u64,
    }

    macro_rules! sizes_with {
        ($load:meta, $save:meta) => {{
            #[effect(env = "env")]
            #[requires(Numbers)]
            #[$load]
            async fn load(payload: [u64; 4]) -> Result<u64, u64> {
                let mut sum = 0;
                for index in 0..4 {
                    sum += env.numbers().read(payload[index]).await?;
                }
                Ok(sum)
            }

            #[effect(env = "env")]
            #[requires(Numbers)]
            #[$save]
            async fn save(offset: u64) -> Result<u64, u64> {
                let sum = load([offset; 4]).await?;
                for _ in 0..2 {
                    match env.numbers().write(sum).await {
                        Ok(()) => return Ok(sum),
                        Err(_) => {}
                    }
                }
                Err(env.numbers().read(0).await.unwrap_or(0))
            }

            let app = App { numbers: 1 };
            assert_eq!(block_on(save(1).run_with(&app)), Ok(8));
            [
                size_of_effect(|| load([1; 4]).provide(&app)),
                size_of_val(&load([1; 4]).run_with(&app)),
                size_of_effect(|| save(1).provide(&app)),
                size_of_val(&save(1).run_with(&app)),
                size_of_val(&save(1).or_else(|_| load([1; 4])).run_with(&app)),
            ]
        }};
    }

    let flat = sizes_with!(
        effects(Read = between(1, 4)),
        effects(Read = between(1, 5), Write = at_most(2))
    );
    let by_outcome = sizes_with!(
        effects(on_ok(Read = exactly(4)), on_err(Read = between(1, 4))),
        effects(
            on_ok(Read = exactly(4), Write = between(1, 2)),
            on_err(Read = between(1, 5), Write = at_most(2))
        )
    );
    assert_eq!(by_outcome, flat);
}

#[test]
fn counting_the_iterations_of_a_loop_costs_nothing() {
    struct Read;

    const COUNT: u64 = 4;

    #[service]
    trait Numbers {
        #[emits(Read)]
        async fn read(&self, index: u64) -> Result<u64, u64>;
    }

    impl Numbers for u64 {
        async fn read(&self, index: u64) -> Result<u64, u64> {
            std::future::ready(Ok(*self + index)).await
        }
    }

    #[derive(Environment)]
    struct App {
        #[provides(Numbers)]
        numbers: u64,
    }

    macro_rules! size_with {
        ($range:expr) => {{
            #[effect(env = "env")]
            #[requires(Numbers)]
            #[effects(Read = unlimited)]
            async fn sum(offset: u64) -> Result<u64, u64> {
                let mut sum = 0;
                for index in $range {
                    sum += env.numbers().read(index + offset).await?;
                }
                Ok(sum)
            }

            let app = App { numbers: 1 };
            assert_eq!(block_on(sum(0).run_with(&app)), Ok(10));
            size_of_val(&sum(0).run_with(&app))
        }};
    }

    assert_eq!(size_with!(0..4), size_with!(identity(0..4)));
    assert_eq!(size_with!(0..COUNT), size_with!(identity(0..COUNT)));
    assert_eq!(size_with!(0..=3), size_with!(identity(0..=3)));
    assert_eq!(size_with!([0, 1, 2, 3]), size_with!(identity([0, 1, 2, 3])));
}

#[test]
fn futures_grow_linearly_when_graded_effects_are_passed_to_effects() {
    type Nothing = grade!();

    #[effect]
    #[effects()]
    async fn number() -> Result<u64, u64> {
        Ok(1)
    }

    #[effect(env = "env: R")]
    #[effects()]
    async fn graded<R: Copy>(
        operation: Effect<impl Computation<R, Output = u64, Error = u64, Grade = Nothing>>,
    ) -> Result<u64, u64> {
        Ok(env.provide_to(operation).await? + 1)
    }

    assert_linear([
        size_of_future(|| graded(graded(number()))),
        size_of_future(|| graded(graded(graded(graded(number()))))),
        size_of_future(|| {
            graded(graded(graded(graded(graded(graded(graded(graded(
                number(),
            ))))))))
        }),
    ]);
}

#[test]
fn an_environment_is_stored_once() {
    fn program<R>() -> Effect<impl Computation<R, Output = u64, Error = u64>> {
        number()
            .and_then(|_| number())
            .and_then(|_| number())
            .zip(number())
            .map(|(value, _)| value)
            .or_else(|_| number())
    }

    #[effect]
    async fn nested() -> Result<u64, u64> {
        Ok(program().await? + number().await?)
    }

    let env = [0_u8; 4 * KIBIBYTE];
    let overhead = size_of_val(&program().run());
    assert!(size_of_val(&program().run_with(env)) <= size_of_val(&env) + overhead);
    let overhead = size_of_val(&nested().run());
    assert!(size_of_val(&nested().run_with(env)) <= size_of_val(&env) + overhead);
    assert!(size_of_val(&nested().run_with(&env)) <= overhead + size_of::<[usize; 8]>());
}

/// Runs ten nested wrappers. If they need too much stack, the process aborts.
#[test]
fn deep_wrappers_fit_on_a_small_stack() {
    const NAME: &str = "deep_wrappers_fit_on_a_small_stack";
    if std::env::var_os(CHILD).is_some() {
        let run = || block_on(nest!(wrap 1 2 3 4 5 6 7 8 9 10).run_with(()));
        let thread = thread::Builder::new().stack_size(256 * KIBIBYTE);
        assert_eq!(thread.spawn(run).unwrap().join().unwrap(), Ok(11));
        return;
    }

    let child = Command::new(std::env::current_exe().unwrap())
        .args([NAME, "--exact"])
        .env(CHILD, NAME)
        .output()
        .unwrap();
    let output = String::from_utf8_lossy(&child.stdout);
    assert!(child.status.success(), "{:?}: {output}", child.status);
    assert!(output.contains("1 passed"), "{output}");
}
