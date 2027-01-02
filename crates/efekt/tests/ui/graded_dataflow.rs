//! Functions whose variables do not say what the contract needs.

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
#[effects(Read = exactly(ids.len()))]
async fn another_length(ids: &[u64], others: &[u64]) -> Result<(), String> {
    let n = ids.len();
    let n = if n > 0 { others.len() } else { n };
    for index in 0..n {
        let _ = env.store().read(&ids[index]).await;
    }
    Ok(())
}

#[effect]
#[requires(Store)]
#[effects(Read = exactly(ids.len()))]
async fn changed_length(ids: &[u64], others: &[u64]) -> Result<(), String> {
    let mut n = ids.len();
    if n > 3 {
        n = others.len();
    }
    for index in 0..n {
        let _ = env.store().read(&ids[index]).await;
    }
    Ok(())
}

#[effect]
#[requires(Store)]
#[effects(Read = exactly(ids.len()))]
async fn late_length(ids: &[u64]) -> Result<(), String> {
    let n;
    n = ids.len() / 2;
    for index in 0..n {
        let _ = env.store().read(&ids[index]).await;
    }
    Ok(())
}

#[effect]
#[requires(Store)]
#[effects(Read = exactly(ids.len()))]
async fn calculated_length(ids: &[u64]) -> Result<(), String> {
    let n = ids.len().wrapping_sub(1);
    for index in 0..n {
        let _ = env.store().read(&ids[index]).await;
    }
    Ok(())
}

#[effect]
#[requires(Store)]
#[effects(Read = exactly(ids.len()))]
async fn changed_condition(ids: &[u64]) -> Result<(), String> {
    let mut is_empty = ids.is_empty();
    is_empty |= ids.len() == 7;
    if !is_empty {
        let _ = read_all(ids).await;
    }
    Ok(())
}

#[effect]
#[requires(Store)]
#[effects(Read = exactly(ids.len()))]
async fn negated_twice(ids: &[u64]) -> Result<(), String> {
    let is_empty = ids.is_empty();
    let some = !is_empty;
    if !some {
        let _ = read_all(ids).await;
    }
    Ok(())
}

#[effect]
#[requires(Store)]
#[effects(Read = exactly(ids.len()))]
async fn one_more(ids: &[u64]) -> Result<(), String> {
    let count = ids.len();
    let some = count > 1;
    if some {
        let _ = read_all(ids).await;
    }
    Ok(())
}

#[effect]
#[requires(Store)]
#[effects(Read = exactly(ids.len()))]
async fn half_known(ids: &[u64], is_allowed: bool) -> Result<(), String> {
    let is_done = ids.is_empty() || is_allowed;
    if !is_done {
        let _ = read_all(ids).await;
    }
    Ok(())
}

#[effect]
#[requires(Store)]
#[effects(Read = at_most(ids.len()))]
async fn evaluated_before(ids: &[u64]) -> Result<(), String> {
    let is_found = !ids.is_empty() && env.store().read(&ids[0]).await.is_ok();
    if is_found {
        let _ = env.store().read(&ids[0]).await;
    }
    Ok(())
}

#[effect]
#[requires(Store)]
#[effects(Read = exactly(ids.len()))]
async fn inner_name(ids: &[u64]) -> Result<(), String> {
    let n = ids.len();
    for n in 0..2 {
        if n > 0 {
            let _ = read_all(&ids[..]).await;
        }
    }
    if n > 0 { Ok(()) } else { Err(String::new()) }
}

macro_rules! with_name {
    ($name:ident) => {
        #[effect]
#[requires(Store)]
        #[effects(Read = exactly(ids.len()))]
        async fn name_of_a_macro(ids: &[u64]) -> Result<(), String> {
            let $name = ids.len() > 3;
            let some = ids.len() > 0;
            if $name {
                let _ = read_all(ids).await;
            }
            let _ = some;
            Ok(())
        }
    };
}

with_name!(some);

#[effect]
#[requires(Store)]
#[effects(Read = at_most(ids.len()))]
async fn one_of_two_conditions(ids: &[u64], is_allowed: bool) -> Result<(), String> {
    let has_enough = ids.len() >= 2;
    let is_ready = has_enough || is_allowed;
    if is_ready {
        let _ = env.store().read(&0).await;
        let _ = env.store().read(&1).await;
    }
    Ok(())
}

#[effect]
#[requires(Store)]
#[effects(Read = exactly(ids.len()))]
async fn length_of_an_inner_block(ids: &[u64], others: &[u64]) -> Result<(), String> {
    let n = ids.len();
    {
        let n = others.len();
        for index in 0..n {
            let _ = env.store().read(&others[index]).await;
        }
    }
    let _ = n;
    Ok(())
}

fn main() {}
