use efekt::{Environment, service};

mod domain {
    #[efekt::service]
    pub trait Database {}
}

use domain::Database as Renamed;

struct Primary;
impl Renamed for Primary {}

#[derive(Environment)]
struct App {
    #[provides(Renamed)]
    primary: Primary,
    #[provides(domain::Database)]
    secondary: Primary,
}

#[service]
trait Unused {}

fn main() {}
