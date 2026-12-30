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
    let _: Effect<_> = qualified(1)
        .and_then(|()| calls_generic_functions(1))
        .and_then(|_| repeated())
        .and_then(|_| generic_loop([1, 2, 3]))
        .map(drop)
        .provide::<_, ()>(application::Env {
            database: Nothing,
            mailer: Nothing,
        });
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
