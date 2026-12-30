use efekt::{Environment, service};

#[service]
trait Database {}

trait Ordinary {}

#[derive(Environment)]
struct App<T> {
    #[provides(Missing)]
    missing: T,
    #[provides(Ordinary)]
    ordinary: T,
    #[provides(Database<u64>)]
    generic: T,
}

fn main() {}
