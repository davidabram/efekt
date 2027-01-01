//! Contracts that do not hold for every length of a slice.

use efekt::{effect, service};

struct Read;
struct Write;

#[service]
trait Store {
    #[emits(Read)]
    async fn read(&self, id: &u64) -> Result<u64, String>;
    #[emits(Write)]
    async fn write(&self, id: &u64) -> Result<(), String>;
}

#[effect]
#[requires(Store)]
#[effects(Read = at_most(ids.len()))]
async fn twice_for_each(ids: &[u64]) -> Result<(), String> {
    for id in ids {
        env.store().read(id).await?;
        env.store().read(id).await?;
    }
    Ok(())
}

#[effect]
#[requires(Store)]
#[effects(Read = at_most(ids.len()))]
async fn one_more(ids: &[u64]) -> Result<(), String> {
    for id in ids {
        env.store().read(id).await?;
    }
    env.store().read(&0).await?;
    Ok(())
}

#[effect]
#[requires(Store)]
#[effects(Write = exactly(ids.len()))]
async fn only_sometimes(ids: &[u64]) -> Result<(), String> {
    for id in ids {
        if *id > 0 {
            let _ = env.store().write(id).await;
        }
    }
    Ok(())
}

#[effect]
#[requires(Store)]
#[effects(Read = exactly(ids.len()))]
async fn stops_at_an_error(ids: &[u64]) -> Result<(), String> {
    for id in ids {
        env.store().read(id).await?;
    }
    Ok(())
}

#[effect]
#[requires(Store)]
#[effects(Read = at_least(ids.len() + 1))]
async fn too_few(ids: &[u64]) -> Result<(), String> {
    for id in ids {
        let _ = env.store().read(id).await;
    }
    Ok(())
}

#[effect]
#[requires(Store)]
#[effects(on_ok(Read = between(1, ids.len() + 1)), on_err(Read = unlimited))]
async fn nothing_if_empty(ids: &[u64]) -> Result<(), String> {
    for id in ids {
        env.store().read(id).await?;
    }
    Ok(())
}

#[effect]
#[requires(Store)]
#[effects(Read = at_most(ids.len() * 100))]
async fn for_each_pair(ids: &[u64], others: &[u64]) -> Result<(), String> {
    for _ in ids {
        for other in others {
            env.store().read(other).await?;
        }
    }
    Ok(())
}

#[effect]
#[requires(Store)]
#[effects(Read = exactly(ids.len() * 1_000_001))]
async fn a_million_for_each(ids: &[u64]) -> Result<(), String> {
    for id in ids {
        for _ in 0..1_000_000 {
            let _ = env.store().read(id).await;
        }
    }
    Ok(())
}

fn main() {}
