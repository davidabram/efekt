use efekt::{effect, service};

struct Read;
struct Write;

mod audit {
    pub struct Read;
}

#[service]
trait Database {
    #[emits(Read)]
    async fn find_user(&self, id: u64) -> Result<u64, String>;

    #[emits(Write)]
    async fn save_user(&self, id: u64) -> Result<(), String>;

    #[emits(audit::Read)]
    async fn find_entry(&self, id: u64) -> Result<u64, String>;
}

#[effect]
#[requires(Database)]
#[effects(Read = exactly(1), Write = exactly(1))]
async fn touch(id: u64) -> Result<(), String> {
    let user = env.database().find_user(id).await;
    env.database().save_user(user.unwrap_or(id)).await
}

#[effect]
#[requires(Database)]
#[effects(Read = unlimited)]
async fn rename(id: u64) -> Result<(), String> {
    touch(id).await
}

#[effect]
#[requires(Database)]
#[effects()]
async fn nothing(id: u64) -> Result<u64, String> {
    env.database().find_user(id).await
}

/// The branches have nothing else to complain about.
#[effect]
#[requires(Database)]
#[effects()]
async fn sometimes(id: u64) -> Result<u64, String> {
    let user = if id > 0 {
        env.database().find_user(id).await?
    } else {
        0
    };
    Ok(user)
}

#[effect]
#[requires(Database)]
#[effects(Read = exactly(1))]
async fn same_name(id: u64) -> Result<u64, String> {
    env.database().find_entry(id).await
}

fn main() {}
