use efekt::{effect, service};

struct Read;

#[service]
trait Database {
    #[emits(Read)]
    async fn find_user(&self, id: u64) -> Result<u64, String>;
}

#[effect]
#[requires(Database)]
#[effects(Read = exactly(1))]
async fn load(id: u64) -> Result<u64, String> {
    env.database().find_user(id).await
}

#[effect]
#[requires(Database)]
#[effects(Read = exactly(2))]
async fn load_pair(first: u64, second: u64) -> Result<(u64, u64), String> {
    let first = load(first).await?;
    let second = load(second).await?;
    Ok((first, second))
}

#[effect]
#[requires(Database)]
#[effects(Read = exactly(1))]
async fn maybe_load(enabled: bool, id: u64) -> Result<(), String> {
    if enabled {
        load(id).await?;
    }
    Ok(())
}

#[effect]
#[requires(Database)]
#[effects(Read = at_least(1))]
async fn load_unless_empty(ids: &[u64]) -> Result<u64, String> {
    if ids.is_empty() {
        return Ok(0);
    }
    load(ids[0]).await
}

#[effect]
#[requires(Database)]
#[effects(Read = at_least(1))]
async fn load_all(ids: &[u64]) -> Result<(), String> {
    for id in ids {
        load(*id).await?;
    }
    Ok(())
}

#[effect]
#[requires(Database)]
#[effects(Read = exactly(1))]
async fn never() -> Result<(), String> {
    Ok(())
}

fn main() {}
