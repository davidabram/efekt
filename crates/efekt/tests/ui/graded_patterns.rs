//! Functions that rely on more than a pattern says about a length.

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
async fn element_decides(ids: &[u64]) -> Result<(), String> {
    match ids {
        [0, rest @ ..] => {
            let _ = env.store().read(&0).await;
            let _ = read_all(rest).await;
        }
        _ => {}
    }
    Ok(())
}

#[effect]
#[requires(Store)]
#[effects(Read = exactly(ids.len()))]
async fn guard_decides(ids: &[u64], is_allowed: bool) -> Result<(), String> {
    match ids.len() {
        1.. if is_allowed => read_all(ids).await,
        _ => Ok(()),
    }
}

const LIMIT: usize = 3;

#[effect]
#[requires(Store)]
#[effects(Read = exactly(ids.len()))]
async fn constant_decides(ids: &[u64]) -> Result<(), String> {
    match ids.len() {
        LIMIT => Ok(()),
        _ => read_all(ids).await,
    }
}

#[effect]
#[requires(Store)]
#[effects(Read = exactly(ids.len()))]
async fn forgotten_element(ids: &[u64]) -> Result<(), String> {
    let [first, _, rest @ ..] = ids else {
        return read_all(ids).await;
    };
    let _ = env.store().read(first).await;
    read_all(rest).await
}

#[effect]
#[requires(Store)]
#[effects(Read = at_most(ids.len()))]
async fn range_ends_too_late(ids: &[u64]) -> Result<(), String> {
    let count = ids.len();
    match count {
        0..=2 => {}
        3.. => {
            for id in 0..4 {
                env.store().read(&id).await?;
            }
        }
    }
    Ok(())
}

#[effect]
#[requires(Store)]
#[effects(Read = exactly(ids.len()))]
async fn first_arm_wins(ids: &[u64]) -> Result<(), String> {
    match ids {
        [] | [_] => {}
        [_, ..] => {
            let _ = read_all(ids).await;
        }
    }
    Ok(())
}

#[effect]
#[requires(Store)]
#[effects(Read = at_most(ids.len()))]
async fn fails_too_late(ids: &[u64]) -> Result<(), String> {
    for id in 0..2 {
        env.store().read(&id).await?;
    }
    let [_, _, ..] = ids else {
        panic!("the budget is exceeded already");
    };
    Ok(())
}

#[effect]
#[requires(Store)]
#[effects(on_ok(Read = exactly(ids.len())), on_err(Read = at_most(1)))]
async fn outcome_of_the_rest(ids: &[u64]) -> Result<(), String> {
    let is_empty = ids.is_empty();
    if is_empty {
        return Ok(());
    }
    let [head, tail @ ..] = ids else {
        return Ok(());
    };
    env.store().read(head).await?;
    for id in tail {
        env.store().read(id).await?;
    }
    Ok(())
}

macro_rules! rest {
    () => {
        ..
    };
}

#[effect]
#[requires(Store)]
#[effects(Read = at_most(ids.len()))]
async fn macro_is_the_rest(ids: &[u64]) -> Result<(), String> {
    match ids {
        [first, rest!()] => {
            let _ = env.store().read(first).await;
            let _ = env.store().read(first).await;
        }
        _ => {}
    }
    Ok(())
}

#[effect]
#[requires(Store)]
#[effects(Read = at_most(ids.len()))]
async fn macro_is_a_named_rest(ids: &[u64]) -> Result<(), String> {
    let [first, _others @ rest!()] = ids else {
        return Ok(());
    };
    let _ = env.store().read(first).await;
    let _ = env.store().read(first).await;
    Ok(())
}

#[effect]
#[requires(Store)]
#[effects(Read = at_most(ids.len()))]
async fn failed_guard(ids: &[u64], is_allowed: bool) -> Result<(), String> {
    match ids.len() {
        0 if is_allowed => {}
        _ => {
            let _ = env.store().read(&0).await;
        }
    }
    Ok(())
}

fn main() {}
