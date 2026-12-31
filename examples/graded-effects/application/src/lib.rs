//! Workflows that know the effects of the domain only through its contracts.

pub mod strict;

use domain::{
    BATCH, load_batch, load_pair, load_user, retry, save_user, save_with_retries, welcome,
};
use efekt::{Computation, Effect, Environment, effect, grade};
pub use services;
use services::effects::{self, Email, Read, Write};
use services::{Database, HasDatabase, HasMailer, Mailer, ServiceError, User};

/// Activates a user, saves the change and sends the welcome message.
#[effect]
#[requires(Database, Mailer)]
#[effects(
    Read = between(1, 2),
    Write = at_most(1),
    Email = at_most(1),
    effects::Network = at_most(1),
)]
pub async fn activate_user(id: u64) -> Result<User, ServiceError> {
    let mut user = retry(load_user(id), load_user(id)).await?;
    if user.active {
        return Ok(user);
    }
    user.active = true;
    save_user(&user).await?;
    welcome(&user).await?;
    Ok(user)
}

/// Returns whether two users are active, and how often the first one has changed.
#[effect]
#[requires(Database)]
#[effects(Read = at_most(2), effects::audit::Read = at_most(1))]
pub async fn compare(first: u64, second: u64) -> Result<(bool, usize), ServiceError> {
    let (first, second) = load_pair(first, second).await?;
    let changes = env.database().count_changes(first.id).await?;
    Ok((first.active && second.active, changes))
}

/// Loads two batches of users.
#[effect]
#[requires(Database)]
#[effects(Read = exactly(10))]
pub async fn load_two_batches(first: u64) -> Result<Vec<User>, ServiceError> {
    let mut users = load_batch(first).await.unwrap_or_default();
    users.extend(load_batch(first + BATCH).await?);
    Ok(users)
}

/// Activates every user of a batch, and stops at the first one that cannot be saved.
#[effect]
#[requires(Database)]
#[effects(Read = exactly(5), Write = at_most(20))]
pub async fn activate_batch(first: u64) -> Result<usize, ServiceError> {
    let mut users = load_batch(first).await?.into_iter();
    let mut activated = 0;
    for _ in 0..BATCH {
        let Some(user) = users.next() else { break };
        if user.active {
            continue;
        }
        save_with_retries(&User {
            active: true,
            ..user
        })
        .await?;
        activated += 1;
    }
    Ok(activated)
}

/// Searches three batches for a user that is not active.
#[effect]
#[requires(Database)]
#[effects(Read = between(1, 15))]
pub async fn find_inactive() -> Result<Option<u64>, ServiceError> {
    for batch in 0..3 {
        for offset in 0..BATCH {
            let user = load_user(batch * BATCH + offset).await?;
            if !user.active {
                return Ok(Some(user.id));
            }
        }
    }
    Ok(None)
}

/// What [`copy_user`] does.
pub type CopyUser = grade!(Read = exactly(1), Write = at_most(1));

/// Copies a user, with combinators instead of an `async fn`.
pub fn copy_user<R: HasDatabase>(
    from: u64,
    to: u64,
) -> Effect<impl Computation<R, Output = (), Error = ServiceError, Grade = CopyUser>> {
    load_user(from)
        .map(move |user| User { id: to, ..user })
        .and_then(store)
        .check_grade()
}

/// Saves a user that it owns.
#[effect]
#[requires(Database)]
#[effects(Write = exactly(1))]
pub async fn store(user: User) -> Result<(), ServiceError> {
    save_user(&user).await
}

/// An environment that supplies each service whose field implements it.
#[derive(Debug, Default, Environment)]
pub struct Env<D, M> {
    /// The database.
    #[provides(Database)]
    pub database: D,
    /// The mailer.
    #[provides(Mailer)]
    pub mailer: M,
}
