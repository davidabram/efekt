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

/// The effects of a loop are the same for every outcome of a result from before the loop.
#[effect]
#[requires(Store)]
#[effects(on_ok(Read = exactly(6)), on_err(Read = between(1, 4)))]
async fn inspected_in_a_loop() -> Result<u32, ()> {
    let result = batch().await;
    for _ in 0..2 {
        if result.is_ok() {
            let _ = env.store().read().await;
        }
    }
    result
}

/// A `break` can leave the block before, so that the effects in it count for every outcome.
#[effect]
#[requires(Store)]
#[effects(on_ok(Read = between(4, 5)), on_err(Read = between(1, 4)))]
async fn inspected_in_a_labeled_block(flag: bool) -> Result<u32, ()> {
    let result = batch().await;
    'block: {
        if flag {
            break 'block;
        }
        if result.is_ok() {
            let _ = env.store().read().await;
        }
    }
    result
}

/// The effects of a branch belong to the outcome that decides about it, but not to those of the
/// operations in it as well.
#[effect]
#[requires(Store)]
#[effects(on_ok(Read = exactly(8)), on_err(Read = between(1, 8)))]
async fn dependent() -> Result<u32, ()> {
    let first = batch().await;
    let second = if first.is_ok() { batch().await } else { Err(()) };
    first?;
    second
}

/// Reads once if it fails.
#[effect]
#[requires(Store)]
#[effects(on_ok(), on_err(Read = exactly(1)))]
async fn attempt() -> Result<u32, ()> {
    let _ = env.store().read().await;
    Err(())
}

/// The contract is accepted if it lists both outcomes, even though they are equal.
#[effect]
#[requires(Store)]
#[effects(Read = exactly(1))]
async fn without_outcomes_in_the_contract() -> Result<u32, ()> {
    let result = attempt().await;
    if result.is_ok() {
        let _ = env.store().read().await;
    }
    result
}

#[effect]
#[requires(Store)]
#[effects(on_ok(Read = exactly(1)), on_err(Read = exactly(1)))]
async fn with_equal_outcomes_in_the_contract() -> Result<u32, ()> {
    let result = attempt().await;
    if result.is_ok() {
        let _ = env.store().read().await;
    }
    result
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
