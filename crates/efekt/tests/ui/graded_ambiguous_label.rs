use efekt::{effect, service};

struct Read;

type Alias = Read;

#[service]
trait Database {
    #[emits(Read)]
    async fn find_user(&self, id: u64) -> Result<u64, String>;
}

#[effect]
#[requires(Database)]
#[effects(Read = at_most(1), Alias = at_most(1))]
async fn load(id: u64) -> Result<u64, String> {
    env.database().find_user(id).await
}

/// Both groups name the same type, but the macro sees two names.
#[effect]
#[requires(Database)]
#[effects(on_ok(Read = exactly(1)), on_err(Alias = exactly(1)))]
async fn in_two_groups() -> Result<u64, String> {
    env.database().find_user(1).await
}

fn main() {}
