//! Stores results in variables, and declares contracts that the functions can violate.

use efekt::{effect, service};

pub struct Read;

#[service]
pub trait Store {
    #[emits(Read)]
    async fn read(&self) -> Result<u32, ()>;
}

/// Reads twice if it succeeds, and once or twice if it fails.
#[effect]
#[requires(Store)]
#[effects(on_ok(Read = exactly(2)), on_err(Read = between(1, 2)))]
pub async fn load() -> Result<u32, ()> {
    env.store().read().await?;
    env.store().read().await
}

#[effect]
#[requires(Store)]
#[effects(Read = exactly(1))]
pub async fn extra() -> Result<u32, ()> {
    env.store().read().await
}

/// An error does not always read twice.
#[effect]
#[requires(Store)]
#[effects(on_ok(Read = exactly(2)), on_err(Read = exactly(2)))]
pub async fn forwarded() -> Result<u32, ()> {
    let result = load().await;
    result
}

#[effect]
#[requires(Store)]
#[effects(on_ok(Read = exactly(2)), on_err(Read = between(1, 2)))]
pub async fn inverted() -> Result<u32, ()> {
    let result = load().await;
    match result {
        Ok(_) => Err(()),
        Err(()) => Ok(1),
    }
}

/// Succeeds before anything depends on the outcome.
#[effect]
#[requires(Store)]
#[effects(on_ok(Read = exactly(2)), on_err(Read = between(1, 2)))]
pub async fn succeeded_early() -> Result<u32, ()> {
    let result = load().await;
    if false {
        return result;
    }
    Ok(1)
}

/// The operation between the two happens in any case.
#[effect]
#[requires(Store)]
#[effects(on_ok(Read = exactly(3)), on_err(Read = between(1, 3)))]
pub async fn uninterrupted() -> Result<u32, ()> {
    let result = load().await;
    let _ = extra().await;
    let _ = extra().await;
    result
}

/// If the operation in the middle fails, nothing is known about the first one.
#[effect]
#[requires(Store)]
#[effects(on_ok(Read = exactly(3)), on_err(Read = exactly(3)))]
pub async fn interrupted() -> Result<u32, ()> {
    let result = load().await;
    extra().await?;
    result
}

/// The second operation starts although the first one has failed.
#[effect]
#[requires(Store)]
#[effects(on_ok(Read = exactly(4)), on_err(Read = between(3, 4)))]
pub async fn both() -> Result<u32, ()> {
    let first = load().await;
    let second = load().await;
    first?;
    second
}

/// The success of one result says nothing about the other one.
#[effect]
#[requires(Store)]
#[effects(on_ok(Read = exactly(4)), on_err(Read = between(2, 4)))]
pub async fn dropped() -> Result<u32, ()> {
    let first = load().await;
    let second = load().await;
    let _ = first;
    second
}

/// An inspection does not repeat the effects, but it does not undo them either.
#[effect]
#[requires(Store)]
#[effects(on_ok(Read = exactly(2)), on_err(Read = between(1, 2)))]
pub async fn repeated() -> Result<u32, ()> {
    let result = load().await;
    let copy = result;
    if copy.is_err() {
        return load().await;
    }
    result
}

/// The last iteration says nothing about the ones before.
#[effect]
#[requires(Store)]
#[effects(on_ok(Read = exactly(4)), on_err(Read = between(2, 4)))]
pub async fn iterated() -> Result<u32, ()> {
    let mut last = Err(());
    for _ in 0..2 {
        let result = load().await;
        last = result;
    }
    last
}

/// A success ends the loop in any iteration.
#[effect]
#[requires(Store)]
#[effects(on_ok(Read = exactly(2)), on_err(Read = between(2, 4)))]
pub async fn retried() -> Result<u32, ()> {
    for _ in 0..2 {
        let result = load().await;
        if result.is_ok() {
            return result;
        }
    }
    Err(())
}

/// One of two results, which depends on neither of them.
#[effect]
#[requires(Store)]
#[effects(on_ok(Read = exactly(4)), on_err(Read = between(2, 4)))]
pub async fn chosen(first: bool) -> Result<u32, ()> {
    let one = load().await;
    let other = load().await;
    let result = if first { one } else { other };
    result
}

/// Nothing is known about an outcome that is a value of its own.
#[effect]
#[requires(Store)]
#[effects(on_ok(Read = exactly(2)), on_err(Read = exactly(1)))]
pub async fn remembered() -> Result<u32, ()> {
    let result = load().await;
    let is_ok = result.is_ok();
    if is_ok { Err(()) } else { Ok(1) }
}

#[effect]
#[effects()]
pub async fn idle() -> Result<u32, ()> {
    Ok(1)
}

/// The iterations read, whatever is known about the results from before the loop.
#[effect]
#[requires(Store)]
#[effects(on_ok(Read = at_most(1)), on_err(Read = at_most(1)))]
pub async fn repeatedly_decided() -> Result<u32, ()> {
    let first = idle().await;
    let second = idle().await;
    for _ in 0..3 {
        let result = extra().await;
        if result.is_err() && second.is_err() {
            return second;
        }
    }
    first?;
    second
}

/// The same with the other operator, for the number of reads that the function guarantees.
#[effect]
#[requires(Store)]
#[effects(on_ok(Read = at_least(4)), on_err(Read = at_least(2)))]
pub async fn repeatedly_decided_otherwise() -> Result<u32, ()> {
    let first = idle().await;
    let second = idle().await;
    for _ in 0..3 {
        let result = extra().await;
        if result.is_ok() || second.is_ok() {
            continue;
        }
        return second;
    }
    first?;
    second
}

/// The value of the condition always succeeds, but only if the function gets there.
#[effect]
#[requires(Store)]
#[effects(on_ok(Read = exactly(2)), on_err(Read = exactly(2)))]
pub async fn decided_by_a_success() -> Result<u32, ()> {
    let result = load().await;
    if let Ok(_) = Ok::<u32, ()>(result?) {
        return result;
    }
    extra().await
}

/// Both outcomes of the value in the block are possible.
#[effect]
#[requires(Store)]
#[effects(on_ok(Read = exactly(2)), on_err(Read = exactly(2)))]
pub async fn decided_by_a_block() -> Result<u32, ()> {
    let first = extra().await;
    match {
        let second = extra().await;
        second
    } {
        Ok(_) => first,
        Err(()) => extra().await,
    }
}

/// A variable from a pattern has no known outcome in the statement that introduces it.
#[effect]
#[requires(Store)]
#[effects(on_ok(Read = exactly(1)), on_err(Read = exactly(1)))]
pub async fn decided_by_another_name() -> Result<u32, ()> {
    let first = extra().await;
    match first {
        other => match other {
            Ok(_) => other,
            Err(()) => extra().await,
        },
    }
}

/// Nothing depends on the outcome, but the condition has an effect of its own.
#[effect]
#[requires(Store)]
#[effects(on_ok(Read = exactly(1)), on_err(Read = exactly(1)))]
pub async fn looks_after_an_operation() -> Result<u32, ()> {
    let result = extra().await;
    if {
        let _ = extra().await;
        result.is_ok()
    } {}
    result
}

/// The second operation depends on the outcome of the first one.
#[effect]
#[requires(Store)]
#[effects(on_ok(Read = exactly(1)), on_err(Read = exactly(1)))]
pub async fn looks_before_an_operation() -> Result<u32, ()> {
    let result = extra().await;
    if result.is_ok() && extra().await == Ok(1) {}
    result
}

/// The arms of the `match` have no effects, in contrast to its value.
#[effect]
#[requires(Store)]
#[effects(on_ok(Read = exactly(1)), on_err(Read = exactly(1)))]
pub async fn matches_after_an_operation() -> Result<u32, ()> {
    let result = extra().await;
    match {
        let _ = extra().await;
        result
    } {
        Ok(_) | Err(()) => {}
    }
    result
}

/// Only one of the branches is empty.
#[effect]
#[requires(Store)]
#[effects(on_ok(Read = exactly(1)), on_err(Read = exactly(1)))]
pub async fn looks_with_an_alternative() -> Result<u32, ()> {
    let result = extra().await;
    if result.is_ok() {
    } else {
        let _ = extra().await;
    }
    result
}

/// Both outcomes lead to the end of the block.
#[effect]
#[requires(Store)]
#[effects(on_ok(Read = exactly(2)), on_err(Read = between(1, 2)))]
pub async fn in_a_conditional_block() -> Result<u32, ()> {
    #[cfg(all())]
    {
        let result = load().await;
        if result.is_ok() {
            let _ = extra().await;
        }
        result?;
    }
    Ok(1)
}

/// The function only returns early in another configuration.
#[effect]
#[requires(Store)]
#[effects(on_ok(Read = exactly(2)), on_err(Read = between(1, 2)))]
pub async fn after_a_disabled_block() -> Result<u32, ()> {
    let result = load().await;
    #[cfg(any())]
    {
        result?;
        let other = extra().await;
        other?;
    }
    if result.is_err() {
        let _ = extra().await;
    }
    result
}

/// The operation in the condition is evaluated if the function does not know the outcome.
#[effect]
#[requires(Store)]
#[effects(on_ok(Read = exactly(2)), on_err(Read = between(1, 2)))]
pub async fn in_a_condition_that_is_evaluated() -> Result<u32, ()> {
    let result = load().await;
    if let Err(()) = result
        && let Ok(_) = extra().await
    {}
    result
}

fn main() {}
