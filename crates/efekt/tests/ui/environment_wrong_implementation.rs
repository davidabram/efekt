use efekt::{Environment, service};

#[service]
trait Database {}

struct NotADatabase;

#[derive(Environment)]
struct App {
    #[provides(Database)]
    database: NotADatabase,
}

fn main() {}
