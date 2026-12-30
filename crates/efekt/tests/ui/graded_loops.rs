#![allow(clippy::never_loop)]

use efekt::{effect, service};

struct Read;
struct Write;

const RETRIES: u64 = 4;

#[service]
trait Database {
    #[emits(Read)]
    async fn load(&self, id: u64) -> Result<Option<u64>, String>;

    #[emits(Write)]
    async fn save(&self, id: u64) -> Result<(), String>;
}

#[effect]
#[requires(Database)]
#[effects(Read = at_most(3))]
async fn too_many_iterations() -> Result<(), String> {
    for id in 0..4 {
        env.database().load(id).await?;
    }
    Ok(())
}

#[effect]
#[requires(Database)]
#[effects(Read = exactly(3))]
async fn an_inclusive_range() -> Result<(), String> {
    for id in 0..=3 {
        let _ = env.database().load(id).await;
    }
    Ok(())
}

#[effect]
#[requires(Database)]
#[effects(Read = exactly(5))]
async fn too_few_iterations() -> Result<(), String> {
    for id in 0..RETRIES {
        let _ = env.database().load(id).await;
    }
    Ok(())
}

#[effect]
#[requires(Database)]
#[effects(Read = exactly(4))]
async fn an_error_ends_the_loop() -> Result<(), String> {
    for id in 0..4 {
        env.database().load(id).await?;
    }
    Ok(())
}

#[effect]
#[requires(Database)]
#[effects(Read = exactly(10))]
async fn a_break_ends_the_loop() -> Result<(), String> {
    for id in 0..10 {
        if env.database().load(id).await == Ok(None) {
            break;
        }
    }
    Ok(())
}

#[effect]
#[requires(Database)]
#[effects(Read = exactly(10), Write = exactly(10))]
async fn a_continue_skips_an_operation() -> Result<(), String> {
    for id in 0..10 {
        if env.database().load(id).await == Ok(None) {
            continue;
        }
        let _ = env.database().save(id).await;
    }
    Ok(())
}

#[effect]
#[requires(Database)]
#[effects(Read = at_most(11))]
async fn nested_loops() -> Result<(), String> {
    for first in 0..3 {
        for second in 0..4 {
            let _ = env.database().load(first * second).await;
        }
    }
    Ok(())
}

#[effect]
#[requires(Database)]
#[effects(Read = at_most(100))]
async fn an_unknown_number_of_iterations(ids: &[u64]) -> Result<(), String> {
    for id in ids {
        env.database().load(*id).await?;
    }
    Ok(())
}

#[effect]
#[requires(Database)]
#[effects(Read = exactly(4))]
async fn a_variable_that_looks_like_a_constant(id: u64) -> Result<(), String> {
    #[allow(non_snake_case)]
    let RETRY: u64 = id;
    for id in 0..RETRY {
        let _ = env.database().load(id).await;
    }
    Ok(())
}

#[effect]
#[requires(Database)]
#[effects(Read = exactly(6))]
async fn a_limit_that_changes() -> Result<(), String> {
    for first in 0..4 {
        for second in 0..first {
            let _ = env.database().load(second).await;
        }
    }
    Ok(())
}

#[effect]
#[requires(Database)]
#[effects(Write = unlimited)]
async fn an_undeclared_effect() -> Result<(), String> {
    for id in 0..4 {
        for other in 0..4 {
            env.database().load(id * other).await?;
        }
    }
    Ok(())
}

#[effect]
#[requires(Database)]
#[effects(Read = exactly(1))]
async fn a_condition_is_evaluated_more_often() -> Result<(), String> {
    while env.database().load(1).await?.is_some() {}
    Ok(())
}

fn main() {}
