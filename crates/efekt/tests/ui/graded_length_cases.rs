//! Functions that break their contracts for one length, or that ask for too many lengths.

use efekt::{effect, service};

struct Read;

#[service]
trait Store {
    #[emits(Read)]
    async fn read(&self, id: &u64) -> Result<u64, String>;
}

#[effect]
#[requires(Store)]
#[effects(Read = exactly(ids.len()))]
async fn read_all(ids: &[u64]) -> Result<(), String> {
    for id in ids {
        let _ = env.store().read(id).await;
    }
    Ok(())
}

#[effect]
#[requires(Store)]
#[effects(Read = at_most(ids.len()))]
async fn only_wrong_for_4(ids: &[u64]) -> Result<(), String> {
    if ids.len() >= 4 {
        for _ in 0..5 {
            env.store().read(&0).await?;
        }
    }
    Ok(())
}

#[effect]
#[requires(Store)]
#[effects(Read = at_most(ids.len()))]
async fn only_wrong_for_9(ids: &[u64]) -> Result<(), String> {
    if ids.len() > 8 {
        for _ in 0..10 {
            env.store().read(&0).await?;
        }
    }
    Ok(())
}

#[effect]
#[requires(Store)]
#[effects(Read = at_least(ids.len()))]
async fn only_wrong_for_8(ids: &[u64]) -> Result<(), String> {
    if ids.len() <= 8 {
        for _ in 0..7 {
            let _ = env.store().read(&0).await;
        }
        return Ok(());
    }
    read_all(ids).await
}

#[effect]
#[requires(Store)]
#[effects(Read = exactly(ids.len()))]
async fn without_the_third(ids: &[u64]) -> Result<(), String> {
    if ids.len() < 3 {
        return read_all(ids).await;
    }
    let tail = &ids[1..];
    let _ = read_all(&tail[2..]).await;
    read_all(&ids[..2]).await
}

#[effect]
#[requires(Store)]
#[effects(Read = exactly(ids.len()))]
async fn shadowed(ids: &[u64]) -> Result<(), String> {
    if ids.is_empty() {
        return Ok(());
    }
    let ids = &ids[1..];
    read_all(ids).await
}

#[effect]
#[requires(Store)]
#[effects(Read = at_most(a.len() + b.len() + c.len() + d.len()))]
async fn too_many_for_an_upper_limit(
    a: &[u64],
    b: &[u64],
    c: &[u64],
    d: &[u64],
) -> Result<(), String> {
    if a.is_empty() && b.is_empty() && c.is_empty() && !d.is_empty() {
        env.store().read(&0).await?;
        env.store().read(&0).await?;
    }
    Ok(())
}

#[effect]
#[requires(Store)]
#[effects(Read = at_least(a.len() + b.len() + c.len() + d.len()))]
async fn too_many_for_a_lower_limit(
    a: &[u64],
    b: &[u64],
    c: &[u64],
    d: &[u64],
) -> Result<(), String> {
    let _ = (a[0], b[0], c[0]);
    if d.is_empty() {
        return Ok(());
    }
    let _ = (read_all(a).await, read_all(b).await);
    let _ = (read_all(c).await, read_all(d).await);
    Ok(())
}

#[effect]
#[requires(Store)]
#[effects(Read = at_most(a.len() + b.len() + c.len() + d.len()))]
async fn too_many_before_a_panic(
    a: &[u64],
    b: &[u64],
    c: &[u64],
    d: &[u64],
) -> Result<(), String> {
    env.store().read(&0).await?;
    let _ = (a[0], b[0], c[0], d[0]);
    Ok(())
}

fn main() {}
