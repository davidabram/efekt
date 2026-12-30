use efekt::{Computation, Effect, Environment, effect, service};

#[service]
pub trait Database {
    async fn find(&self, id: u64) -> Result<String, String>;
}

#[service]
pub trait Mailer {
    async fn send(&self, name: &str) -> Result<(), String>;
}

impl Database for () {
    async fn find(&self, id: u64) -> Result<String, String> {
        Ok(id.to_string())
    }
}

#[derive(Environment)]
struct OnlyDatabase {
    #[provides(Database)]
    database: (),
}

#[derive(Environment)]
struct WrongMailer {
    #[provides(Database)]
    database: (),
    #[provides(Mailer)]
    mailer: u64,
}

#[effect]
#[requires(Database)]
async fn load(id: u64) -> Result<String, String> {
    env.database().find(id).await
}

#[effect]
#[requires(Database, Mailer)]
async fn notify(id: u64) -> Result<(), String> {
    let name = env.database().find(id).await?;
    env.mailer().send(&name).await
}

#[effect]
#[requires(Database)]
async fn undeclared(name: &str) -> Result<(), String> {
    env.mailer().send(name).await
}

fn combined<R: HasDatabase>() -> Effect<impl Computation<R, Output = (), Error = String>> {
    load(1).and_then(|_| notify(1))
}

fn main() {
    let _ = load(1).run_with(&OnlyDatabase { database: () });
    let _ = notify(1).run_with(&OnlyDatabase { database: () });
    let _ = notify(1).run_with(&WrongMailer {
        database: (),
        mailer: 1,
    });
    let _ = load(1).run();
}
