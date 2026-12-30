//! Prints how the size of effects and futures grows when programs become deeper.
//!
//! ```sh
//! cargo run --release -p efekt --example scaling
//! ```
//!
//! Sizes are measured without creating the values, because the program must also run with a version
//! of efekt whose futures would not fit on the stack.

use std::future::ready;

use efekt::{Computation, Effect, Environment, effect, grade, service};

/// Advances the counter.
struct Count;

#[service]
trait Counter {
    #[emits(Count)]
    async fn next(&self) -> u32;
}

impl Counter for u32 {
    async fn next(&self) -> u32 {
        ready(*self).await
    }
}

#[derive(Environment)]
struct App {
    #[provides(Counter)]
    counter: u32,
}

#[effect]
#[requires(Counter)]
async fn load(id: u32) -> Result<u32, ()> {
    Ok(env.counter().next().await + id)
}

#[effect(env = "env: R")]
async fn wrap<R: Copy, A: Default, E>(
    operation: Effect<impl Computation<R, Output = A, Error = E>>,
) -> Result<A, E> {
    Ok(operation.run_with(*env).await.unwrap_or_default())
}

#[effect]
#[requires(Counter)]
#[effects(Count = exactly(1))]
async fn graded_load(id: u32) -> Result<u32, ()> {
    Ok(env.counter().next().await + id)
}

#[effect(env = "env: R")]
#[effects(Count = exactly(1))]
async fn graded_wrap<R: Copy, A: Default, E>(
    operation: Effect<
        impl Computation<R, Output = A, Error = E, Grade = grade!(Count = exactly(1))>,
    >,
) -> Result<A, E> {
    Ok(env.provide_to(operation).await.unwrap_or_default())
}

fn recover<R, A: Default, E>(
    operation: Effect<impl Computation<R, Output = A, Error = E>>,
) -> Effect<impl Computation<R, Output = A, Error = E>> {
    operation.or_else(|_| Effect::succeed(A::default()))
}

fn increment<R, E>(
    operation: Effect<impl Computation<R, Output = u32, Error = E>>,
) -> Effect<impl Computation<R, Output = u32, Error = E>> {
    operation.map(|value| value + 1)
}

async fn native_load(app: &App, id: u32) -> Result<u32, ()> {
    Ok(app.counter().next().await + id)
}

async fn native_wrap<A: Default, E>(operation: impl Future<Output = Result<A, E>>) -> Result<A, E> {
    Ok(operation.await.unwrap_or_default())
}

macro_rules! nested {
    ($(
        $name:ident / $graded:ident / $native:ident
            => $inner:ident / $graded_inner:ident / $native_inner:ident
    ),* $(,)?) => {
        $(
            #[effect]
            #[requires(Counter)]
            #[effects(Count = exactly(1))]
            async fn $graded(id: u32) -> Result<u32, ()> {
                Ok($graded_inner(id).await? + 1)
            }

            #[effect]
            #[requires(Counter)]
            async fn $name(id: u32) -> Result<u32, ()> {
                Ok($inner(id).await? + 1)
            }

            async fn $native(app: &App, id: u32) -> Result<u32, ()> {
                Ok($native_inner(app, id).await? + 1)
            }
        )*
    };
}

nested! {
    nested_1 / graded_1 / native_1 => load / graded_load / native_load,
    nested_2 / graded_2 / native_2 => nested_1 / graded_1 / native_1,
    nested_3 / graded_3 / native_3 => nested_2 / graded_2 / native_2,
    nested_4 / graded_4 / native_4 => nested_3 / graded_3 / native_3,
    nested_5 / graded_5 / native_5 => nested_4 / graded_4 / native_4,
    nested_6 / graded_6 / native_6 => nested_5 / graded_5 / native_5,
    nested_7 / graded_7 / native_7 => nested_6 / graded_6 / native_6,
    nested_8 / graded_8 / native_8 => nested_7 / graded_7 / native_7,
    nested_9 / graded_9 / native_9 => nested_8 / graded_8 / native_8,
    nested_10 / graded_10 / native_10 => nested_9 / graded_9 / native_9,
    nested_11 / graded_11 / native_11 => nested_10 / graded_10 / native_10,
    nested_12 / graded_12 / native_12 => nested_11 / graded_11 / native_11,
}

macro_rules! around {
    ($wrapper:ident, $operation:expr;) => { $operation };
    ($wrapper:ident, $operation:expr; $level:tt $($rest:tt)*) => {
        $wrapper(around!($wrapper, $operation; $($rest)*))
    };
}

fn size<T>(_: impl FnOnce() -> T) -> usize {
    size_of::<T>()
}

fn wrappers(app: &App) {
    println!("effects passed to effects");
    println!("depth       effect       future       graded  combinators  async functions");
    macro_rules! row {
        ($depth:literal: $($level:tt)*) => {
            println!(
                "{:>5} {:>12} {:>12} {:>12} {:>12} {:>16}",
                $depth,
                size(|| around!(wrap, load(1); $($level)*).provide::<_, ()>(app)),
                size(|| around!(wrap, load(1); $($level)*).run_with(app)),
                size(|| around!(graded_wrap, graded_load(1); $($level)*).run_with(app)),
                size(|| around!(recover, load(1); $($level)*).run_with(app)),
                size(|| around!(native_wrap, native_load(app, 1); $($level)*)),
            );
        };
    }
    row!(0:);
    row!(1: _);
    row!(2: _ _);
    row!(4: _ _ _ _);
    row!(6: _ _ _ _ _ _);
    row!(8: _ _ _ _ _ _ _ _);
    row!(10: _ _ _ _ _ _ _ _ _ _);
    row!(12: _ _ _ _ _ _ _ _ _ _ _ _);
}

fn calls(app: &App) {
    println!("\neffectful functions that await each other");
    println!("depth       future       graded  async functions");
    macro_rules! rows {
        ($($depth:literal: $name:ident, $graded:ident, $native:ident;)*) => {
            $(println!(
                "{:>5} {:>12} {:>12} {:>16}",
                $depth,
                size(|| $name(1).run_with(app)),
                size(|| $graded(1).run_with(app)),
                size(|| $native(app, 1)),
            );)*
        };
    }
    rows! {
        0: load, graded_load, native_load;
        1: nested_1, graded_1, native_1;
        2: nested_2, graded_2, native_2;
        4: nested_4, graded_4, native_4;
        8: nested_8, graded_8, native_8;
        12: nested_12, graded_12, native_12;
    }
}

fn combinators(app: &App) {
    println!("\ncombinators that follow each other");
    println!("depth          map       and_then          zip");
    macro_rules! chain {
        ($operation:expr;) => { $operation };
        ($operation:expr; $level:tt $($rest:tt)*) => {
            chain!($operation; $($rest)*).and_then(|value| Effect::succeed(value + 1))
        };
    }
    macro_rules! pairs {
        ($operation:expr;) => { $operation };
        ($operation:expr; $level:tt $($rest:tt)*) => {
            pairs!($operation; $($rest)*).zip(load(1)).map(|(first, second)| first + second)
        };
    }
    macro_rules! row {
        ($depth:literal: $($level:tt)*) => {
            println!(
                "{:>5} {:>12} {:>14} {:>12}",
                $depth,
                size(|| around!(increment, load(1); $($level)*).run_with(app)),
                size(|| chain!(load(1); $($level)*).run_with(app)),
                size(|| pairs!(load(1); $($level)*).run_with(app)),
            );
        };
    }
    row!(1: _);
    row!(2: _ _);
    row!(4: _ _ _ _);
    row!(8: _ _ _ _ _ _ _ _);
    row!(12: _ _ _ _ _ _ _ _ _ _ _ _);
}

fn step<R>(value: u8) -> Effect<impl Computation<R, Output = u8, Error = ()>> {
    Effect::from_env(async move |_: &R| {
        ready(()).await;
        Ok(value + 1)
    })
}

fn program<R>() -> Effect<impl Computation<R, Output = u8, Error = ()>> {
    step(0).and_then(step).and_then(step)
}

fn row<R>(name: &str, environment: fn() -> R) {
    let future = size(|| program().run_with(environment()));
    println!("{name:>13} {:>12} {future:>12}", size_of::<R>());
}

fn environments() {
    println!("\nthree steps in environments of different sizes");
    println!("  environment         size       future");
    row("()", || ());
    row("&[u8; 4096]", || &[0_u8; 4096]);
    row("[u8; 1024]", || [0_u8; 1024]);
    row("[u8; 4096]", || [0_u8; 4096]);
}

fn main() {
    let app = App { counter: 1 };
    wrappers(&app);
    calls(&app);
    combinators(&app);
    environments();
}
