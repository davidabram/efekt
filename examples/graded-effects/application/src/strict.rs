//! Workflows that know from the contracts of the domain what has happened before an error.

use domain::strict;
use efekt::{Computation, Effect, effect, grade};
use services::effects::{Query as Lookup, Read, Write};
use services::{Database, HasDatabase, ServiceError, User};

/// Loads three batches of four users.
#[effect]
#[requires(Database)]
#[effects(on_ok(Read = exactly(12)), on_err(Read = between(1, 12)))]
pub async fn load_all(first: u64) -> Result<Vec<User>, ServiceError> {
    let mut users = strict::load_batch(first).await?;
    users.extend(strict::load_batch(first + 4).await?);
    users.extend(strict::load_batch(first + 8).await?);
    Ok(users)
}

/// Loads three batches of four users in a loop.
#[effect]
#[requires(Database)]
#[effects(on_ok(Lookup = exactly(12)), on_err(Lookup = between(1, 12)))]
pub async fn load_all_in_a_loop(first: u64) -> Result<usize, ServiceError> {
    let mut count = 0;
    for batch in 0..3 {
        count += strict::load_batch(first + 4 * batch).await?.len();
    }
    Ok(count)
}

/// Passes on the result of another crate, without looking at it.
#[effect]
#[requires(Database)]
#[effects(on_ok(Read = exactly(4)), on_err(Read = between(1, 4)))]
pub async fn load_first_batch() -> Result<Vec<User>, ServiceError> {
    strict::load_batch(0).await
}

/// Swaps two users. It writes only if both exist.
#[effect]
#[requires(Database)]
#[effects(
    on_ok(Read = exactly(2), Write = exactly(2)),
    on_err(Read = between(1, 2), Write = at_most(2)),
)]
pub async fn swap(first: u64, second: u64) -> Result<(), ServiceError> {
    let (one, other) = strict::load_both(first, second).await?;
    domain::save_user(&User { id: second, ..one }).await?;
    domain::save_user(&User { id: first, ..other }).await
}

/// What [`retry_batch`] does.
pub type RetryBatch = grade!(on_ok(Read = between(4, 8)), on_err(Read = between(2, 8)));

/// Loads a batch again if the first attempt fails.
pub fn retry_batch<R: HasDatabase>(
    first: u64,
) -> Effect<impl Computation<R, Output = Vec<User>, Error = ServiceError, Grade = RetryBatch>> {
    strict::load_batch(first)
        .or_else(move |_| strict::load_batch(first))
        .check_grade()
}
