use std::rc::Rc;

use efekt::{Environment, effect, service};

#[service]
trait Database {
    async fn find(&self, id: u64) -> Result<String, String>;
}

struct LocalDatabase;

impl Database for LocalDatabase {
    async fn find(&self, id: u64) -> Result<String, String> {
        let id = Rc::new(id);
        std::future::ready(()).await;
        Ok(id.to_string())
    }
}

#[derive(Environment)]
struct App {
    #[provides(Database)]
    database: LocalDatabase,
}

#[effect]
#[requires(Database)]
async fn load(id: u64) -> Result<String, String> {
    env.database().find(id).await
}

#[effect]
#[requires(Database)]
async fn load_twice(id: u64) -> Result<String, String> {
    load(id).await?;
    load(id).await
}

#[effect]
async fn hold(value: u64) -> Result<u64, String> {
    let value = Rc::new(value);
    std::future::ready(()).await;
    Ok(*value)
}

fn spawn(_: impl Future + Send + 'static) {}

fn main() {
    let app = App {
        database: LocalDatabase,
    };
    spawn(load_twice(1).provide(app).run());
    spawn(hold(1).run());
}
