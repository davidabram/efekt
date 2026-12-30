//! Attempts to use the environment of a graded function without being noticed.

use efekt::{effect, service};

struct Read;

#[service]
trait Database {
    #[emits(Read)]
    async fn find_user(&self, id: u64) -> Result<u64, String>;
}

#[effect]
#[requires(Database)]
#[effects(Read = exactly(1))]
async fn load(id: u64) -> Result<u64, String> {
    env.database().find_user(id).await
}

async fn with_environment<R: HasDatabase>(env: &R) -> Result<u64, String> {
    env.database().find_user(1).await
}

async fn with_service(database: &impl Database) -> Result<u64, String> {
    database.find_user(1).await
}

#[effect]
#[requires(Database)]
#[effects()]
async fn runs_an_effect_by_hand() -> Result<u64, String> {
    load(1).run_with(env).await
}

#[effect]
#[requires(Database)]
#[effects()]
async fn passes_the_environment_on() -> Result<u64, String> {
    with_environment(&env).await
}

#[effect]
#[requires(Database)]
#[effects()]
async fn passes_a_service_on() -> Result<u64, String> {
    with_service(env.database()).await
}

#[effect]
#[requires(Database)]
#[effects()]
async fn awaits_in_a_block() -> Result<u64, String> {
    let block = async { env.database().find_user(1).await };
    block.await
}

#[effect]
#[requires(Database)]
#[effects()]
async fn runs_an_effect_in_a_block() -> Result<u64, String> {
    let block = async { load(1).run_with(env).await };
    block.await
}

#[effect]
#[requires(Database)]
#[effects()]
async fn awaits_a_stored_operation() -> Result<u64, String> {
    let operation = env.database().find_user(1);
    let stored = Some(operation);
    match stored {
        Some(operation) => operation.await,
        None => Ok(0),
    }
}

macro_rules! leave {
    ($value:expr) => {
        return Ok($value)
    };
}

#[effect]
#[requires(Database)]
#[effects(Read = exactly(1))]
async fn leaves_in_a_macro(id: u64) -> Result<u64, String> {
    if id == 0 {
        leave!(0);
    }
    load(id).await
}

macro_rules! find {
    ($env:ident) => {
        $env.database().find_user(1).await
    };
}

#[effect]
#[requires(Database)]
#[effects()]
async fn awaits_in_a_macro() -> Result<u64, String> {
    find!(env)
}

fn main() {}
