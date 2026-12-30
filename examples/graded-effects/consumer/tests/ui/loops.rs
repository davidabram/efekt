//! States contracts that do not follow from the contracts of functions with loops in other crates.

use application::services::{Database, HasDatabase, ServiceError};
use application::{activate_batch, find_inactive, load_two_batches};
use domain::BATCH;
use efekt::effect;
use effect_labels::{Read, Write};

#[effect]
#[requires(Database)]
#[effects(Read = exactly(9))]
async fn one_too_few() -> Result<(), ServiceError> {
    load_two_batches(1).await?;
    Ok(())
}

#[effect]
#[requires(Database)]
#[effects(Read = exactly(11))]
async fn one_too_many() -> Result<(), ServiceError> {
    load_two_batches(1).await?;
    Ok(())
}

/// Each iteration loads two batches.
#[effect]
#[requires(Database)]
#[effects(Read = exactly(10))]
async fn repeated() -> Result<(), ServiceError> {
    for batch in 0..2 {
        let _ = load_two_batches(batch * 10).await;
    }
    Ok(())
}

/// The constant of the other crate is 5.
#[effect]
#[requires(Database)]
#[effects(Read = exactly(40))]
async fn by_a_constant_of_another_crate() -> Result<(), ServiceError> {
    for batch in 0..BATCH {
        let _ = load_two_batches(batch * 10).await;
    }
    Ok(())
}

/// The search can end early, but the other crate does not say so for the writes.
#[effect]
#[requires(Database)]
#[effects(Read = exactly(20), Write = at_most(20))]
async fn ends_early() -> Result<(), ServiceError> {
    find_inactive().await?;
    activate_batch(1).await?;
    Ok(())
}

fn main() {}
