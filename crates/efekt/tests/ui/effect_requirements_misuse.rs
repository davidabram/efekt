use efekt::{effect, service};

#[service]
trait Database {
    fn find(&self, id: u64) -> u64;
}

#[effect]
#[requires]
async fn no_list() -> Result<(), ()> {
    Ok(())
}

#[effect]
#[requires()]
async fn empty() -> Result<(), ()> {
    Ok(())
}

#[effect]
#[requires("Database")]
async fn text() -> Result<(), ()> {
    Ok(())
}

#[effect]
#[requires(Database<u64>)]
async fn generic() -> Result<(), ()> {
    Ok(())
}

#[effect]
#[requires(Database, domain::Mailer)]
#[requires(domain::Mailer)]
async fn duplicate() -> Result<(), ()> {
    Ok(())
}

#[effect]
#[requires(Database)]
async fn hidden(env: u64) -> Result<u64, ()> {
    Ok(env.database().find(env))
}

fn main() {}
