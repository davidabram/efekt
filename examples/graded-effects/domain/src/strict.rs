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
///
/// The signature mentions the plan, so that a generic effect that receives this one can be `Send`.
pub fn load_both<R: HasDatabase>(
    first: u64,
    second: u64,
) -> Effect<
    impl Computation<
        R,
        Output = (User, User),
        Error = ServiceError,
        Plan = impl Sized,
        Grade = AllOrNothing,
    >,
> {
    super::load_user(first)
        .zip(super::load_user(second))
        .check_grade()
}

/// Runs an effect that reads two users, and saves another one if it fails.
///
/// The result stays in a variable while the function saves the user.
#[effect(env = "env: R")]
#[requires(Database)]
#[effects(
    on_ok(effect_labels::Query = exactly(2)),
    on_err(effect_labels::Query = between(1, 2), effect_labels::Write = exactly(1)),
)]
pub async fn or_save<R: Clone, A>(
    operation: Effect<impl Computation<R, Output = A, Error = ServiceError, Grade = AllOrNothing>>,
    user: &User,
) -> Result<A, ServiceError> {
    let result = env.provide_to(operation).await;
    if result.is_err() {
        let _ = super::save_user(user).await;
    }
    result
}
