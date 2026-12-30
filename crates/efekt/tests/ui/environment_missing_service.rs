use efekt::{Computation, Effect, Environment, service};

#[service]
trait Database {
    async fn find(&self, id: u64) -> Result<u64, String>;
}

#[service]
trait Mailer {
    async fn send(&self, id: u64) -> Result<(), String>;
}

struct Memory;

impl Database for Memory {
    async fn find(&self, id: u64) -> Result<u64, String> {
        Ok(id)
    }
}

#[derive(Environment)]
struct App<D, M> {
    #[provides(Database)]
    database: D,
    #[provides(Mailer)]
    mailer: M,
}

fn load<R: HasDatabase>(id: u64) -> Effect<impl Computation<R, Output = u64, Error = String>> {
    Effect::from_env(async move |env: &R| env.database().find(id).await)
}

fn send<R: HasMailer>(id: u64) -> Effect<impl Computation<R, Output = (), Error = String>> {
    Effect::from_env(async move |env: &R| env.mailer().send(id).await)
}

fn main() {
    let partial = App {
        database: Memory,
        mailer: (),
    };
    let _ = load(1).run_with(&partial);
    let _ = load(1).and_then(send).run_with(&partial);
}
