//! Checks how much memory effects need, relative to other programs instead of exact sizes.
//!
//! The effects nest at most ten levels, because full debug information takes long to generate for
//! more. The `scaling` example measures deeper programs.

use std::process::Command;
use std::thread;

use efekt::{Computation, Effect, effect};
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
