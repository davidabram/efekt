//! Refers to labels, services and functions of other crates in every way that Rust allows.

#![deny(warnings)]

use application::services::{Database as Users, HasDatabase as HasUsers, ServiceError, User};
use domain::load_user as find;
use efekt::{Computation, Effect, effect, grade};
use effect_labels::Read as Lookup;

mod prelude {
    pub use services::effects::*;

    pub type Fetch = Query;
}

/// Performs both effects that are called `Read`.
#[effect]
#[requires(Users)]
#[effects(Lookup = exactly(1), prelude::audit::Read = exactly(1))]
async fn renamed(id: u64) -> Result<usize, ServiceError> {
    let _ = find(id).await;
    env.database().count_changes(id).await
}

#[effect]
#[requires(services::Database, services::Mailer)]
#[effects(
    prelude::Fetch = between(2, 3),
    ::effect_labels::audit::Read = exactly(1),
    prelude::Write = at_most(1),
    ::services::effects::Email = at_most(1),
    prelude::Network = at_most(1),
)]
async fn qualified(id: u64) -> Result<(), ServiceError> {
    let changes = renamed(id).await;
    application::activate_user(id).await?;
    changes.map(drop)
}

type Twice = grade!(prelude::Read = between(1, 2));

/// Keeps the grade of a generic function that it calls, and stays generic itself.
fn generic<R: HasUsers + Clone>(
    id: u64,
) -> Effect<impl Computation<R, Output = u64, Error = ServiceError, Grade = Twice>> {
    domain::retry(find(id), find(id))
        .map(|User { id, .. }| id)
        .check_grade()
}

#[effect]
#[requires(Users)]
#[effects(Lookup = at_most(4))]
async fn calls_generic_functions(id: u64) -> Result<u64, ServiceError> {
    let (first, _) = domain::load_pair(id, id).await?;
    generic(first.id).await
}

/// Multiplies a contract of another crate with a constant of a third one.
#[effect]
#[requires(Users)]
#[effects(prelude::Fetch = exactly(50), prelude::Write = at_most(20))]
async fn repeated() -> Result<usize, ServiceError> {
    let mut found = 0;
    for batch in 0..domain::BATCH {
        found += application::load_two_batches(batch * 10).await.map_or(0, |users| users.len());
    }
    for id in 0..domain::BATCH {
        let _ = domain::save_with_retries(&User { id, active: true }).await;
    }
    Ok(found)
}

type Batches = grade!(
    on_ok(prelude::Fetch = exactly(16)),
    on_err(prelude::Fetch = between(1, 16)),
);

/// Multiplies contracts of another crate that depend on the outcome, and stays generic.
fn strict<R: HasUsers + Clone>()
-> Effect<impl Computation<R, Output = usize, Error = ServiceError, Grade = Batches>> {
    application::strict::load_all(0)
        .and_then(|users| domain::strict::load_batch(12).map(move |more| users.len() + more.len()))
        .check_grade()
}

/// Adds an effect of its own, which happens only after a success.
#[effect]
#[requires(services::Database)]
#[effects(
    on_ok(Lookup = exactly(16), prelude::Write = exactly(1)),
    on_err(Lookup = between(1, 16), prelude::Write = at_most(1)),
)]
async fn strict_and_store(user: &User) -> Result<usize, ServiceError> {
    let count = match strict().await {
        Ok(count) => count,
        Err(error) => return Err(error),
    };
    domain::save_user(user).await.map(|()| count)
}

/// Keeps results of other crates in variables, and passes them on through further ones.
#[effect]
#[requires(Users)]
#[effects(
    on_ok(Lookup = exactly(6), prelude::audit::Read = exactly(1)),
    on_err(Lookup = between(2, 6), prelude::audit::Read = exactly(1), prelude::Write = at_most(1)),
)]
async fn keeps_results(user: &User) -> Result<usize, ServiceError> {
    let both = domain::strict::or_save(domain::strict::load_both(0, 1), user).await;
    let batch = application::strict::load_first_batch().await;
    let batch = batch;
    let changes = env.database().count_changes(user.id).await;
    let users = match both {
        Ok((first, _)) => usize::from(first.active) + batch?.len(),
        Err(error) => return Err(error),
    };
    changes.or(Ok(users))
}

/// Writes twice: another crate does so after an error, and this function after a success.
#[effect]
#[requires(Users)]
#[effects(Lookup = at_most(6), prelude::Write = exactly(2))]
async fn needs_no_outcomes_in_its_contract(user: &User) -> Result<usize, ServiceError> {
    let both = domain::strict::or_save(domain::strict::load_both(0, 1), user).await;
    let other = application::strict::load_and_save(4, user).await;
    match both {
        Ok((first, _)) => domain::save_user(&first).await.map(|()| 2),
        Err(error) => other.map(|users| users.len()).map_err(|_| error),
    }
}

/// The number of effects and the environment are those of the caller.
#[effect(env = "env: R")]
#[effects(on_ok(Lookup = between(1, 2)), on_err(Lookup = exactly(2)))]
async fn twice<R: Clone, A, E>(
    first: Effect<impl Computation<R, Output = A, Error = E, Grade = domain::ReadOnce>>,
    second: Effect<impl Computation<R, Output = A, Error = E, Grade = domain::ReadOnce>>,
) -> Result<A, E> {
    let first = env.provide_to(first).await;
    if first.is_ok() {
        return first;
    }
    env.provide_to(second).await
}

/// Repeats a generic function of another crate.
#[effect(env = "env: R")]
#[requires(Users)]
#[effects(Lookup = between(3, 6))]
async fn generic_loop<R>(ids: [u64; 3]) -> Result<u64, ServiceError> {
    let mut sum = 0;
    for index in 0..3 {
        sum += generic(ids[index]).await.unwrap_or_default();
    }
    Ok(sum)
}

fn main() {
    let env = application::Env {
        database: Nothing,
        mailer: Nothing,
    };
    let _: Effect<_> = qualified(1)
        .and_then(|()| calls_generic_functions(1))
        .and_then(|_| repeated())
        .and_then(|_| generic_loop([1, 2, 3]))
        .and_then(|_| strict_and_store(&User { id: 1, active: true }))
        .and_then(|_| keeps_results(&User { id: 1, active: true }))
        .and_then(|_| needs_no_outcomes_in_its_contract(&User { id: 1, active: true }))
        .and_then(|_| twice(find(1), find(2)))
        .map(drop)
        .provide::<_, ()>(&env);
}

struct Nothing;

impl services::Database for Nothing {
    async fn find_user(&self, id: u64) -> Result<User, ServiceError> {
        Err(ServiceError::NotFound(id))
    }

    async fn save_user(&self, _: &User) -> Result<(), ServiceError> {
        Err(ServiceError::Unavailable)
    }

    async fn count_changes(&self, id: u64) -> Result<usize, ServiceError> {
        Err(ServiceError::NotFound(id))
    }

    async fn clean_up(&self) -> Result<(), ServiceError> {
        Ok(())
    }
}

impl services::Mailer for Nothing {
    async fn send_welcome(&self, _: &User) -> Result<(), ServiceError> {
        Err(ServiceError::Unavailable)
    }
}
