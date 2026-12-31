//! States contracts that do not follow from the contracts that other crates have for each outcome.

use application::services::{Database, HasDatabase, ServiceError, User};
use application::strict::{load_all, load_all_in_a_loop, retry_batch};
use domain::strict::{load_batch, load_both};
use efekt::effect;
use effect_labels::Read;

/// Three batches read twelve times.
#[effect]
#[requires(Database)]
#[effects(on_ok(Read = exactly(11)), on_err(Read = between(1, 12)))]
async fn one_too_few() -> Result<Vec<User>, ServiceError> {
    load_all(0).await
}

/// The last batch can fail as well.
#[effect]
#[requires(Database)]
#[effects(on_ok(Read = exactly(8)), on_err(Read = at_most(4)))]
async fn forgets_the_second_batch() -> Result<(), ServiceError> {
    load_batch(0).await?;
    load_batch(4).await?;
    Ok(())
}

/// A batch that fails does not read four times.
#[effect]
#[requires(Database)]
#[effects(Read = exactly(12))]
async fn ignores_the_error() -> Result<(), ServiceError> {
    let _ = load_all_in_a_loop(0).await;
    Ok(())
}

/// The first attempt has read, too.
#[effect]
#[requires(Database)]
#[effects(on_ok(Read = exactly(4)), on_err(Read = between(2, 8)))]
async fn forgets_the_first_attempt() -> Result<Vec<User>, ServiceError> {
    retry_batch(0).await
}

/// The combinators of the other crate end after the first error.
#[effect]
#[requires(Database)]
#[effects(on_ok(Read = exactly(2)), on_err(Read = exactly(2)))]
async fn always_twice() -> Result<(), ServiceError> {
    load_both(0, 1).await.map(drop)
}

fn main() {}
