//! Effectful functions, whose contracts the compiler checks against the declared services.

extern crate fx as efekt;

pub mod strict;

use std::sync::atomic::{AtomicU64, Ordering};

use effect_labels::{Extend, Query};
use fx::{Computation, Effect, effect, grade};
use services::effects::Write as Change;
use services::{Database, HasDatabase, HasMailer, Mailer, ServiceError, User};

/// Loads a user.
#[effect]
#[requires(Database)]
#[effects(Query = exactly(1))]
pub async fn load_user(id: u64) -> Result<User, ServiceError> {
    env.database().find_user(id).await
}

/// Saves a user.
#[effect]
#[requires(Database)]
#[effects(Change = exactly(1))]
pub async fn save_user(user: &User) -> Result<(), ServiceError> {
    env.database().save_user(user).await
}

/// Sends the welcome message.
#[effect]
#[requires(Mailer)]
#[effects(effect_labels::Email = exactly(1), effect_labels::Network = exactly(1))]
pub async fn welcome(user: &User) -> Result<(), ServiceError> {
    env.mailer().send_welcome(user).await
}

/// Loads two users. If the first one is missing, it does not look for the second one.
#[effect]
#[requires(Database)]
#[effects(effect_labels::Read = between(1, 2))]
pub async fn load_pair(first: u64, second: u64) -> Result<(User, User), ServiceError> {
    let first = load_user(first).await?;
    let second = load_user(second).await?;
    Ok((first, second))
}

/// The number of users that [`load_batch`] loads.
pub const BATCH: u64 = 5;

/// Loads the users with five consecutive identifiers, and leaves out those that are missing.
#[effect]
#[requires(Database)]
#[effects(Query = exactly(5))]
pub async fn load_batch(first: u64) -> Result<Vec<User>, ServiceError> {
    let mut users = Vec::new();
    for offset in 0..BATCH {
        if let Ok(user) = load_user(first + offset).await {
            users.push(user);
        }
    }
    Ok(users)
}

/// Saves a user, and tries again up to three times while the database is unavailable.
#[effect]
#[requires(Database)]
#[effects(Change = between(1, 4))]
pub async fn save_with_retries(user: &User) -> Result<(), ServiceError> {
    for _ in 0..=3 {
        match save_user(user).await {
            Err(ServiceError::Unavailable) => {}
            result => return result,
        }
    }
    Err(ServiceError::Unavailable)
}

/// Removes users that are not in use. Its effects are not known.
#[effect]
#[requires(Database)]
pub async fn clean_up() -> Result<(), ServiceError> {
    env.database().clean_up().await
}

/// Reads once.
pub type ReadOnce = grade!(effect_labels::Read = exactly(1));

/// Runs an effect again if it fails. Any environment, output and error will do.
#[effect(env = "env: R")]
#[effects(effect_labels::Read = between(1, 2))]
pub async fn retry<R: Clone, A, E>(
    first: Effect<impl Computation<R, Output = A, Error = E, Grade = ReadOnce>>,
    second: Effect<impl Computation<R, Output = A, Error = E, Grade = ReadOnce>>,
) -> Result<A, E> {
    match env.provide_to(first).await {
        Ok(output) => Ok(output),
        Err(_) => env.provide_to(second).await,
    }
}

/// Extends a session by a minute.
#[effect]
#[effects(Extend<'_> = exactly(1))]
pub async fn extend(session: &AtomicU64) -> Result<(), ServiceError> {
    add_minute(session).await
}

/// Extends a session by a minute for each user.
#[effect]
#[effects(Extend<'a> = exactly(users.len()))]
pub async fn extend_for<'a>(session: &'a AtomicU64, users: &[u64]) -> Result<(), ServiceError> {
    for _ in users {
        let _ = extend(session).await;
    }
    Ok(())
}

type Once<'a> = grade!(Extend<'a> = exactly(1));

fn add_minute<R>(
    session: &AtomicU64,
) -> Effect<impl Computation<R, Output = (), Error = ServiceError, Grade = Once<'_>>> {
    Effect::from_fn(|| {
        session.fetch_add(60, Ordering::Relaxed);
        Ok(())
    })
    .assume_grade()
}
