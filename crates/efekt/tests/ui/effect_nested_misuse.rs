use efekt::{Computation, Effect, Environment, effect, service};
use pollster::block_on;

#[service]
pub trait Database {
    async fn find(&self, id: u64) -> Result<String, String>;
}

#[service]
pub trait Mailer {
    async fn send(&self, name: &str) -> Result<(), String>;
}

#[derive(Environment)]
struct App<D> {
    #[provides(Database)]
    database: D,
}

impl Database for () {
    async fn find(&self, id: u64) -> Result<String, String> {
        Ok(id.to_string())
    }
}

#[effect]
#[requires(Database)]
async fn load(id: u64) -> Result<String, String> {
    env.database().find(id).await
}

#[effect]
#[requires(Mailer)]
async fn send(name: &str) -> Result<(), String> {
    env.mailer().send(name).await
}

#[effect]
#[requires(Database, Mailer)]
async fn welcome(id: u64) -> Result<(), String> {
    let name = load(id).await?;
    send(&name).await
}

#[effect]
#[requires(Database)]
async fn undeclared(id: u64) -> Result<(), String> {
    let name = load(id).await?;
    send(&name).await
}

#[effect]
async fn not_awaitable() -> Result<u64, String> {
    let number = 42_u64.await;
    Ok(number)
}

struct LoadError;

#[effect]
#[requires(Database)]
async fn wrong_error(id: u64) -> Result<String, LoadError> {
    let name = load(id).await?;
    Ok(name)
}

#[effect]
#[requires(Database)]
async fn in_an_async_block(id: u64) -> Result<String, String> {
    let name = async { load(id).await };
    name.await
}

#[effect(env = "env: R")]
async fn argument<R>(
    effect: Effect<impl Computation<R, Output = u64, Error = String>>,
) -> Result<u64, String> {
    effect.await
}

fn main() {
    let _ = block_on(welcome(1).run_with(&App { database: () }));
}
