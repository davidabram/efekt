//! Functions that rely on more than what they find out about the length of a slice.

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
async fn empty(ids: &[u64]) -> Result<(), String> {
    if ids.is_empty() {
        env.store().read(&0).await?;
    }
    Ok(())
}

#[effect]
#[requires(Store)]
#[effects(Read = exactly(ids.len()))]
async fn without_the_head(ids: &[u64]) -> Result<(), String> {
    if ids.is_empty() {
        return Ok(());
    }
    read_all(&ids[1..]).await
}

#[effect]
#[requires(Store)]
#[effects(Read = at_most(ids.len()))]
async fn twice_the_head(ids: &[u64]) -> Result<(), String> {
    let Some((head, tail)) = ids.split_first() else {
        return Ok(());
    };
    env.store().read(head).await?;
    env.store().read(head).await?;
    read_all(tail).await
}

#[effect]
#[requires(Store)]
#[effects(Read = at_most(ids.len()))]
async fn one_too_many(ids: &[u64]) -> Result<(), String> {
    if ids.len() > 1 {
        for _ in 0..3 {
            env.store().read(&ids[1]).await?;
        }
    }
    Ok(())
}

#[effect]
#[requires(Store)]
#[effects(Read = at_most(ids.len()))]
async fn another_slice(ids: &[u64], others: &[u64]) -> Result<(), String> {
    if !others.is_empty() {
        env.store().read(&others[0]).await?;
    }
    Ok(())
}

#[effect]
#[requires(Store)]
#[effects(Read = at_most(ids.len()))]
async fn after_the_loop(ids: &[u64]) -> Result<(), String> {
    for id in ids {
        if *id == 0 {
            break;
        }
    }
    env.store().read(&0).await?;
    Ok(())
}

#[effect]
#[requires(Store)]
#[effects(Read = at_most(ids.len()))]
async fn before_the_panic(ids: &[u64]) -> Result<(), String> {
    env.store().read(&0).await?;
    let _ = ids[0];
    Ok(())
}

#[effect]
#[requires(Store)]
#[effects(Read = at_most(ids.len()))]
async fn hidden_tail(ids: &[u64], others: &[u64]) -> Result<(), String> {
    if let Some((_, tail)) = ids.split_first()
        && let Some(tail) = Some(others)
    {
        read_all(tail).await?;
    }
    Ok(())
}

#[effect]
#[requires(Store)]
#[effects(Read = at_most(ids.len()))]
async fn tail_of_another_block(ids: &[u64], others: Option<&[u64]>) -> Result<(), String> {
    if let Ok(()) = (if let Some((_, tail)) = ids.split_first() {
        let _ = tail;
        Ok::<(), ()>(())
    } else {
        Err(())
    }) && let Some(tail) = others
    {
        for id in tail {
            env.store().read(id).await?;
        }
    }
    Ok(())
}

#[effect]
#[requires(Store)]
#[effects(Read = exactly(ids.len()))]
async fn some_heads(ids: &[u64]) -> Result<(), String> {
    let Some((0, tail)) = ids.split_first() else {
        return Ok(());
    };
    let _ = env.store().read(&0).await;
    read_all(tail).await
}

#[effect]
#[requires(Store)]
#[effects(Read = at_most(ids.len()))]
async fn left_out(ids: &[u64]) -> Result<(), String> {
    #[cfg(any())]
    if ids.is_empty() {
        return Ok(());
    }
    env.store().read(&0).await?;
    Ok(())
}

struct Repeated<'a>(&'a [u64]);

impl<'a> Repeated<'a> {
    fn split_first(&self) -> Option<(&'a u64, &'a [u64])> {
        Some((&self.0[0], self.0))
    }
}

#[effect]
#[requires(Store)]
#[effects(Read = at_most(ids.len()))]
async fn own_method(ids: &[u64]) -> Result<(), String> {
    let ids = Repeated(ids);
    if let Some((head, tail)) = ids.split_first() {
        env.store().read(head).await?;
        read_all(tail).await?;
    }
    Ok(())
}

macro_rules! two_tails {
    ($tail:ident) => {
        #[effect]
        #[requires(Store)]
        #[effects(Read = at_most(ids.len()))]
        async fn another_tail(ids: &[u64], $tail: &[u64]) -> Result<(), String> {
            if let Some((_, tail)) = ids.split_first() {
                let _ = tail;
                read_all($tail).await?;
            }
            Ok(())
        }
    };
}

two_tails!(tail);

fn main() {}
