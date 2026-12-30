use std::future::ready;

use efekt::{Computation, Effect, effect, grade, service};

struct Read;

#[service]
trait Database {
    #[emits(Read)]
    async fn find_user(&self, id: u64) -> Result<u64, String>;

    async fn count_users(&self) -> Result<u64, String>;

    fn is_open(&self) -> bool;
}

#[service]
trait Clock {
    async fn now(&self) -> u64;
}

#[effect]
#[requires(Database)]
async fn ungraded(id: u64) -> Result<u64, String> {
    env.database().find_user(id).await
}

fn by_hand<R: HasDatabase>() -> Effect<impl Computation<R, Output = u64, Error = String>> {
    Effect::from_env(async |env: &R| env.database().find_user(1).await)
}

#[effect]
#[requires(Database)]
#[effects(Read = unlimited)]
async fn awaits_an_ungraded_effect(id: u64) -> Result<u64, String> {
    ungraded(id).await
}

#[effect]
#[requires(Database)]
#[effects(Read = unlimited)]
async fn awaits_a_handwritten_effect() -> Result<u64, String> {
    by_hand().await
}

#[effect]
#[effects()]
async fn awaits_a_future() -> Result<u64, String> {
    Ok(ready(1).await)
}

#[effect]
#[requires(Database)]
#[effects(Read = unlimited)]
async fn awaits_an_unannotated_method() -> Result<u64, String> {
    env.database().count_users().await
}

#[effect]
#[requires(Database)]
#[effects(Read = unlimited)]
async fn calls_an_unannotated_method() -> Result<bool, String> {
    Ok(env.database().is_open())
}

#[effect]
#[requires(Clock)]
#[effects()]
async fn uses_a_service_without_emits() -> Result<u64, String> {
    Ok(env.clock().now().await)
}

type Unlimited = grade!(Read = unlimited);

fn claims_a_grade<R: HasDatabase>()
-> Effect<impl Computation<R, Output = u64, Error = String, Grade = Unlimited>> {
    ungraded(1).check_grade()
}

fn omits_the_check<R: HasDatabase>()
-> Effect<impl Computation<R, Output = u64, Error = String, Grade = Unlimited>> {
    by_hand()
}

fn main() {}
