//! Every contract in this file is right, but nobody follows the outcomes that it depends on.

use efekt::{effect, service};

struct Read;

#[service]
trait Store {
    #[emits(Read)]
    async fn read(&self) -> Result<u32, ()>;
}

#[effect]
#[requires(Store)]
#[effects(on_ok(Read = exactly(4)), on_err(Read = between(1, 4)))]
async fn batch() -> Result<u32, ()> {
    for _ in 0..4 {
        env.store().read().await?;
    }
    Ok(1)
}

/// The variable could change, even if it does not.
#[effect]
#[requires(Store)]
#[effects(on_ok(Read = exactly(4)), on_err(Read = between(1, 4)))]
async fn mutable() -> Result<u32, ()> {
    let mut result = batch().await;
    result
}

#[effect]
#[requires(Store)]
#[effects(on_ok(Read = exactly(4)), on_err(Read = between(1, 4)))]
async fn in_a_tuple() -> Result<u32, ()> {
    let (result, _) = (batch().await, 1);
    result
}

#[effect]
#[requires(Store)]
#[effects(on_ok(Read = exactly(4)), on_err(Read = between(1, 4)))]
async fn initialized_later() -> Result<u32, ()> {
    let result;
    result = batch().await;
    result
}

/// Only some methods of `Result` keep the outcome of every value.
#[effect]
#[requires(Store)]
#[effects(on_ok(Read = exactly(4)), on_err(Read = between(1, 4)))]
async fn by_a_method() -> Result<u32, ()> {
    let result = batch().await;
    result.ok().ok_or(())
}

#[effect]
#[requires(Store)]
#[effects(on_ok(Read = exactly(4)), on_err(Read = between(1, 4)))]
async fn remembered() -> Result<u32, ()> {
    let result = batch().await;
    let is_ok = result.is_ok();
    if is_ok { Ok(1) } else { Err(()) }
}

/// What a loop learns about a result from before the loop is forgotten at its end.
#[effect]
#[requires(Store)]
#[effects(on_ok(Read = exactly(4)), on_err(Read = between(1, 4)))]
async fn inspected_in_a_loop() -> Result<u32, ()> {
    let result = batch().await;
    for _ in 0..2 {
        result?;
    }
    result
}

/// If several outcomes depend on each other, only the one that matters first is followed.
#[effect]
#[requires(Store)]
#[effects(on_ok(Read = exactly(4)), on_err(Read = between(2, 8)))]
async fn dependent() -> Result<u32, ()> {
    let first = batch().await;
    let second = if first.is_ok() { Ok(1) } else { batch().await };
    second?;
    first
}

/// Someone else introduces another variable with the same name.
macro_rules! function {
    ($name:ident, $variable:ident) => {
        #[effect]
        #[requires(Store)]
        #[effects(on_ok(Read = exactly(4)), on_err(Read = between(1, 4)))]
        async fn $name() -> Result<u32, ()> {
            let result = batch().await;
            let $variable = result;
            result
        }
    };
}

function!(ambiguous, result);

fn main() {}
