//! Batches that end at the first error, and whose contracts tell both outcomes apart.

use fx::{Computation, Effect, effect, grade};
use services::{Database, HasDatabase, ServiceError, User};

/// Loads four users, or ends at the first one that is missing.
#[effect]
#[requires(Database)]
#[effects(
    on_ok(effect_labels::Read = exactly(4)),
    on_err(effect_labels::Read = between(1, 4)),
)]
pub async fn load_batch(first: u64) -> Result<Vec<User>, ServiceError> {
    let mut users = Vec::new();
    for id in 0..4 {
        users.push(super::load_user(first + id).await?);
    }
    Ok(users)
}

/// Reads twice before a success, and once before an error.
pub type AllOrNothing = grade!(
    on_ok(effect_labels::Query = exactly(2)),
    on_err(effect_labels::Query = between(1, 2)),
);

/// Loads two users with combinators.
pub fn load_both<R: HasDatabase>(
    first: u64,
    second: u64,
) -> Effect<impl Computation<R, Output = (User, User), Error = ServiceError, Grade = AllOrNothing>>
{
    super::load_user(first)
        .zip(super::load_user(second))
        .check_grade()
}
