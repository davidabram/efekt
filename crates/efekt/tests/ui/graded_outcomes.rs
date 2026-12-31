//! States contracts that differ from what a function does for one of the outcomes.

use efekt::grade::{AndThen, Exactly, Occurs, OnOutcome, Optional, Then, ThenOptional, Times};
use efekt::{Computation, Effect, effect, grade, service};

pub struct Read;
pub struct Write;
pub struct Log;

#[service]
trait Store {
    #[emits(Read)]
    async fn read(&self) -> Result<u32, u8>;

    #[emits(Write)]
    async fn write(&self, value: u32) -> Result<(), u8>;

    #[emits(Log)]
    async fn log(&self);
}

#[effect]
#[requires(Store)]
#[effects(on_ok(Read = exactly(4)), on_err(Read = between(1, 4)))]
async fn load_batch() -> Result<u32, u8> {
    let mut sum = 0;
    for _ in 0..4 {
        sum += env.store().read().await?;
    }
    Ok(sum)
}

/// Two batches read eight times.
#[effect]
#[requires(Store)]
#[effects(on_ok(Read = exactly(7)), on_err(Read = between(1, 8)))]
async fn miscounts_the_success() -> Result<u32, u8> {
    let first = load_batch().await?;
    Ok(first + load_batch().await?)
}

/// The second batch can fail after the first one.
#[effect]
#[requires(Store)]
#[effects(on_ok(Read = exactly(8)), on_err(Read = at_most(4)))]
async fn forgets_the_second_error() -> Result<u32, u8> {
    let first = load_batch().await?;
    let second = load_batch().await?;
    Ok(first + second)
}

/// An operation that fails has been attempted.
#[effect]
#[requires(Store)]
#[effects(on_ok(Read = exactly(1)), on_err())]
async fn ignores_the_failed_attempt() -> Result<u32, u8> {
    env.store().read().await
}

/// The first iteration can already fail.
#[effect]
#[requires(Store)]
#[effects(on_ok(Read = exactly(10)), on_err(Read = exactly(10)))]
async fn fails_only_at_the_end() -> Result<(), u8> {
    for _ in 0..10 {
        env.store().read().await?;
    }
    Ok(())
}

/// The error path logs.
#[effect]
#[requires(Store)]
#[effects(on_ok(Read = exactly(1)), on_err(Read = exactly(1)))]
async fn has_an_undeclared_effect() -> Result<u32, u8> {
    match env.store().read().await {
        Ok(value) => Ok(value),
        Err(error) => {
            env.store().log().await;
            Err(error)
        }
    }
}

/// Only the error path logs.
#[effect]
#[requires(Store)]
#[effects(on_ok(Log = exactly(1)), on_err(Read = exactly(1), Log = exactly(1)), Write = exactly(0))]
async fn swaps_the_outcomes() -> Result<(), u8> {
    if let Err(error) = env.store().read().await {
        env.store().log().await;
        return Err(error);
    }
    Ok(())
}

/// Nobody knows which outcome the result of `convert` has.
#[effect]
#[requires(Store)]
#[effects(on_ok(Read = exactly(4)), on_err(Read = between(1, 4)))]
async fn converts() -> Result<u32, u8> {
    convert(load_batch().await)
}

fn convert(result: Result<u32, u8>) -> Result<u32, u8> {
    result.or(Ok(0))
}

/// The contract of the callee is the same for both outcomes, so it is not precise enough.
#[effect]
#[requires(Store)]
#[effects(on_ok(Read = exactly(4)), on_err(Read = between(1, 4)))]
async fn relies_on_a_flat_contract() -> Result<u32, u8> {
    flat().await
}

#[effect]
#[requires(Store)]
#[effects(Read = between(1, 4))]
async fn flat() -> Result<u32, u8> {
    load_batch().await
}

/// The outcomes are joined if a contract does not depend on them.
#[effect]
#[requires(Store)]
#[effects(Read = exactly(4))]
async fn forgets_the_error() -> Result<u32, u8> {
    load_batch().await
}

/// Nobody calls it with a type, but the contract is wrong for all of them.
#[effect(env = "env: R")]
#[requires(Store)]
#[effects(on_ok(Read = exactly(4)), on_err(Read = exactly(4)))]
async fn generic<R, T: Default>() -> Result<T, u8> {
    load_batch().await?;
    Ok(T::default())
}

type Batches = grade!(on_ok(Read = exactly(8)), on_err(Read = between(1, 4)));

fn combinators<R: HasStore>()
-> Effect<impl Computation<R, Output = u32, Error = u8, Grade = Batches>> {
    load_batch().and_then(|_| load_batch()).check_grade()
}

/// The second operation adds its effects to those of an error, not to those of a success.
fn an_alternative<R: HasStore>()
-> Effect<impl Computation<R, Output = u32, Error = u8, Grade = grade!(on_ok(Read = between(4, 8)), on_err(Read = between(5, 8)))>>
{
    load_batch().or_else(|_| load_batch()).check_grade()
}

/// An error can also come from the second operation, after a success of the first one.
fn a_sequence<R: HasStore>() -> Effect<
    impl Computation<
        R,
        Output = u32,
        Error = u8,
        Grade = (
            Occurs<Write, OnOutcome<Exactly<Times<0>>, Exactly<Times<1>>>>,
            Then<grade!(on_ok(Read = exactly(4)), on_err(Read = exactly(1))), grade!()>,
        ),
    >,
> {
    load_batch().assume_grade()
}

#[effect]
#[requires(Store)]
#[effects(on_ok(Read = between(1, 4)), on_err(Read = exactly(1), Write = exactly(1)))]
async fn relies_on_the_error_of_a_part() -> Result<u32, u8> {
    a_sequence().await
}

/// The operation can be left out, whatever its own grade says.
fn a_part<R: HasStore>() -> Effect<
    impl Computation<R, Output = u32, Error = u8, Grade = Optional<grade!(Read = exactly(4))>>,
> {
    load_batch().assume_grade()
}

#[effect]
#[requires(Store)]
#[effects(on_ok(Read = exactly(4)), on_err(Read = exactly(4)))]
async fn relies_on_an_optional_part() -> Result<u32, u8> {
    a_part().await
}

/// The outcome tells whether the first part happened, but nothing about the optional one.
fn an_optional_rest<R: HasStore>() -> Effect<
    impl Computation<
        R,
        Output = u32,
        Error = u8,
        Grade = (
            Occurs<Write, OnOutcome<Exactly<Times<0>>, Exactly<Times<1>>>>,
            Optional<grade!(Read = exactly(4))>,
        ),
    >,
> {
    load_batch().assume_grade()
}

/// Even if the operation succeeds, that might be without this part.
#[effect]
#[requires(Store)]
#[effects(on_ok(Read = exactly(4)), on_err(Read = at_most(4), Write = exactly(1)))]
async fn relies_on_an_optional_part_of_a_success() -> Result<u32, u8> {
    an_optional_rest().await
}

/// Even if the operation fails, that might be without this part.
#[effect]
#[requires(Store)]
#[effects(on_ok(Read = at_most(4)), on_err(Read = exactly(4), Write = exactly(1)))]
async fn relies_on_an_optional_part_of_an_error() -> Result<u32, u8> {
    an_optional_rest().await
}

/// Both operations can be left out, and not only the second one.
fn an_optional_sequence<R: HasStore>() -> Effect<
    impl Computation<
        R,
        Output = u32,
        Error = u8,
        Grade = Optional<AndThen<grade!(Read = exactly(1)), grade!(Read = exactly(1))>>,
    >,
> {
    load_batch().assume_grade()
}

#[effect]
#[requires(Store)]
#[effects(Read = between(1, 2))]
async fn relies_on_an_optional_sequence() -> Result<u32, u8> {
    an_optional_sequence().await
}

/// The second operation can be left out.
fn an_optional_end<R: HasStore>() -> Effect<
    impl Computation<
        R,
        Output = u32,
        Error = u8,
        Grade = ThenOptional<grade!(Read = exactly(1)), grade!(Read = exactly(1))>,
    >,
> {
    load_batch().assume_grade()
}

#[effect]
#[requires(Store)]
#[effects(Read = exactly(2))]
async fn relies_on_an_optional_end() -> Result<u32, u8> {
    an_optional_end().await
}

/// The sequence can succeed although its first part fails.
fn another_sequence<R: HasStore>() -> Effect<
    impl Computation<
        R,
        Output = u32,
        Error = u8,
        Grade = (
            Occurs<Write, OnOutcome<Exactly<Times<0>>, Exactly<Times<1>>>>,
            Then<grade!(on_ok(Read = exactly(1)), on_err(Read = exactly(4))), grade!()>,
        ),
    >,
> {
    load_batch().assume_grade()
}

#[effect]
#[requires(Store)]
#[effects(on_ok(Read = exactly(1)), on_err(Read = between(1, 4), Write = exactly(1)))]
async fn relies_on_the_success_of_a_part() -> Result<u32, u8> {
    another_sequence().await
}

/// Reads again after an error.
#[effect]
#[requires(Store)]
#[effects(on_ok(Read = exactly(1)), on_err(Read = exactly(2)))]
async fn load_carefully() -> Result<u32, u8> {
    match env.store().read().await {
        Ok(value) => Ok(value),
        Err(error) => {
            let _ = env.store().read().await;
            Err(error)
        }
    }
}

/// A contract without groups is about a success, too.
#[effect]
#[requires(Store)]
#[effects(Read = exactly(2))]
async fn forgets_the_success() -> Result<u32, u8> {
    load_carefully().await
}

fn forgets_the_success_of_a_grade<R: HasStore>()
-> Effect<impl Computation<R, Output = u32, Error = u8, Grade = grade!(Read = exactly(2))>> {
    load_carefully().check_grade()
}

/// The loop always ends with an operation, unless there is nothing to iterate over.
#[effect]
#[requires(Store)]
#[effects(on_ok(Read = exactly(4)), on_err(Read = between(1, 4)))]
async fn after_an_unknown_loop(count: u32) -> Result<u32, u8> {
    for _ in 0..count {
        return load_batch().await;
    }
    Ok(0)
}

/// The first operation happens if the whole condition is false, or not at all.
#[effect]
#[requires(Store)]
#[effects(on_ok(Read = between(1, 2)), on_err(Read = between(1, 2)))]
async fn after_a_negated_condition(flag: bool) -> Result<u32, u8> {
    if !(flag && env.store().read().await.unwrap_or(0) > 0) {
        return Ok(0);
    }
    env.store().read().await
}

fn from_a_flat_grade<R: HasStore>()
-> Effect<impl Computation<R, Output = u32, Error = u8, Grade = grade!(on_ok(Read = exactly(4)), on_err(Read = between(1, 4)))>>
{
    flat().check_grade()
}

fn main() {}
