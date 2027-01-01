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

/// Loads a batch, saves a user in any case, and then passes the result on.
#[effect]
#[requires(Database)]
#[effects(
    Write = exactly(1),
    on_ok(Read = exactly(4)),
    on_err(Read = between(1, 4)),
)]
pub async fn load_and_save(first: u64, user: &User) -> Result<Vec<User>, ServiceError> {
    let users = strict::load_batch(first).await;
    let _ = domain::save_user(user).await;
    users
}

/// Loads two batches before it looks at either of them, and saves a user if both are complete.
#[effect]
#[requires(Database)]
#[effects(
    on_ok(Lookup = exactly(8), Write = exactly(1)),
    on_err(Lookup = between(2, 8), Write = at_most(1)),
)]
pub async fn load_and_compare(user: &User) -> Result<bool, ServiceError> {
    let first = strict::load_batch(0).await;
    let second = strict::load_batch(4).await;
    let (first, second) = (first?, second?);
    domain::save_user(user).await?;
    Ok(first.len() == second.len())
}

/// Passes an effect of another crate to a generic one, and keeps the results of both.
#[effect]
#[requires(Database)]
#[effects(
    on_ok(Read = exactly(6)),
    on_err(Read = between(2, 6), Write = at_most(1)),
)]
pub async fn load_or_save(user: &User) -> Result<usize, ServiceError> {
    let both = strict::or_save(strict::load_both(0, 1), user).await;
    let batch = load_first_batch().await;
    let (first, second) = both?;
    Ok(batch?.len() + usize::from(first.active) + usize::from(second.active))
}

/// Saves a user in any case. After an error, the other crate has already done so.
///
/// The contract makes no difference between the outcomes, but it relies on those of the other crate.
#[effect]
#[requires(Database)]
#[effects(Lookup = between(1, 2), Write = exactly(1))]
pub async fn load_and_always_save(user: &User) -> Result<(User, User), ServiceError> {
    let both = strict::or_save(strict::load_both(0, 1), user).await;
    if both.is_ok() {
        let _ = domain::save_user(user).await;
    }
    both
}
