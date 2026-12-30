use efekt::{effect, service};

#[service]
trait Database {
    fn find(&self, id: u64) -> u64;
}

mod domain {
    #[efekt::service]
    pub trait Mailer {
        fn send(&self, id: u64);
    }
}

#[effect]
#[requires(Databse)]
async fn misspelled() -> Result<(), ()> {
    Ok(())
}

#[effect]
#[requires(Mailer)]
async fn not_imported() -> Result<(), ()> {
    Ok(())
}

#[effect]
#[requires(std::fmt::Display)]
async fn not_a_service() -> Result<(), ()> {
    Ok(())
}

fn main() {}
