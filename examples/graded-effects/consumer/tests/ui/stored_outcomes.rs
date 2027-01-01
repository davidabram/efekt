//! Keeps results of other crates in variables, and states contracts that do not follow from them.

use application::services::{Database, HasDatabase, ServiceError, User};
use application::strict::{load_and_save, load_or_save};
use domain::strict::{load_batch, load_both, or_save};
use efekt::effect;
use effect_labels::{Read, Write};

/// A batch that fails does not read four times.
#[effect]
#[requires(Database)]
#[effects(Read = exactly(4), Write = exactly(1))]
async fn ignores_the_outcome(user: &User) -> Result<Vec<User>, ServiceError> {
    let users = load_batch(0).await;
    let _ = domain::save_user(user).await;
    users
}

/// Looking at a result later does not undo the effects of the second batch.
#[effect]
#[requires(Database)]
#[effects(on_ok(Read = exactly(8)), on_err(Read = between(1, 8)))]
async fn forgets_the_second_batch() -> Result<usize, ServiceError> {
    let first = load_batch(0).await;
    let second = load_batch(4).await;
    let count = first?.len();
    let third = load_batch(8).await;
    Ok(count + second?.len() + third.map_or(0, |users| users.len()))
}

/// The other crate saves a user if its effect fails.
#[effect]
#[requires(Database)]
#[effects(on_ok(Read = exactly(2)), on_err(Read = between(1, 2)))]
async fn forgets_the_other_user(user: &User) -> Result<bool, ServiceError> {
    let both = or_save(load_both(0, 1), user).await;
    let (first, second) = both?;
    Ok(first == second)
}

/// Both outcomes have the wrong branch.
#[effect]
#[requires(Database)]
#[effects(on_ok(Read = exactly(4), Write = exactly(1)), on_err(Read = between(1, 4), Write = exactly(2)))]
async fn swaps_the_outcomes(user: &User) -> Result<Vec<User>, ServiceError> {
    let users = load_and_save(0, user).await;
    if users.is_ok() {
        let _ = domain::save_user(user).await;
    }
    users
}

/// The other crate has already saved a user after an error.
#[effect]
#[requires(Database)]
#[effects(Read = between(1, 2), Write = exactly(1))]
async fn saves_after_the_wrong_outcome(user: &User) -> Result<bool, ServiceError> {
    let both = or_save(load_both(0, 1), user).await;
    if both.is_err() {
        let _ = domain::save_user(user).await;
    }
    both.map(|(first, second)| first == second)
}

/// The new variable holds another result.
#[effect]
#[requires(Database)]
#[effects(on_ok(Read = exactly(10), Write = exactly(1)), on_err(Read = between(3, 10), Write = exactly(1)))]
async fn confuses_the_results(user: &User) -> Result<usize, ServiceError> {
    let result = load_and_save(0, user).await.map(|users| users.len());
    let result = load_or_save(user).await.and(result);
    result
}

fn main() {}
