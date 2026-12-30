use efekt::{Environment, service};

#[service]
trait Clock {}

#[service]
trait PreciseClock: Clock {}

#[derive(Environment)]
struct App<C> {
    #[provides(PreciseClock)]
    clock: C,
}

fn main() {}
