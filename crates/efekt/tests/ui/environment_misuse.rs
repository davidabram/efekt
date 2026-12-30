use efekt::{Environment, service};

#[service]
trait Database {}

#[service]
trait Mailer {}

#[derive(Environment)]
struct Tuple(#[provides(Database)] ());

#[derive(Environment)]
struct Unit;

#[derive(Environment)]
enum Choice {
    #[provides(Database)]
    First,
}

#[derive(Environment)]
struct Unannotated {
    database: (),
}

#[derive(Environment)]
struct Malformed {
    #[provides]
    missing: (),
    #[provides()]
    empty: (),
    #[provides = "Database"]
    value: (),
    #[provides("Database")]
    quoted: (),
    #[provides(Mailer)]
    valid: (),
}

#[derive(Environment)]
struct Duplicates {
    #[provides(Database)]
    primary: (),
    #[provides(Database, crate::Mailer)]
    secondary: (),
    #[provides(crate::Mailer)]
    mailer: (),
}

#[provides(Database)]
struct WithoutDerive;

fn main() {}
