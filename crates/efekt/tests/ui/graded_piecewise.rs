//! Functions that violate a contract with `min`, `saturating_sub` or a named constant for some length.

use efekt::{effect, service};

struct Read;
struct Write;

#[service]
trait Store {
    #[emits(Read)]
    async fn read(&self, id: &u64) -> Result<u64, String>;

    #[emits(Write)]
    async fn write(&self, id: &u64) -> Result<u64, String>;
}

const PAGE: usize = 10;
const SHORT_PAGE: usize = 9;

#[effect]
#[requires(Store)]
#[effects(Read = exactly(ids.len().min(10)))]
async fn first_ten(ids: &[u64]) -> Result<(), String> {
    for id in ids.iter().take(10) {
        let _ = env.store().read(id).await;
    }
    Ok(())
}

#[effect]
#[requires(Store)]
#[effects(Read = at_most(ids.len().min(9)))]
async fn page_is_too_long(ids: &[u64]) -> Result<(), String> {
    for id in ids.iter().take(10) {
        env.store().read(id).await?;
    }
    Ok(())
}

#[effect]
#[requires(Store)]
#[effects(Read = exactly(ids.len().min(10)))]
async fn page_has_no_limit(ids: &[u64]) -> Result<(), String> {
    for id in ids {
        let _ = env.store().read(id).await;
    }
    Ok(())
}

#[effect]
#[requires(Store)]
#[effects(Read = exactly(ids.len()))]
async fn beginning_is_left_out(ids: &[u64]) -> Result<(), String> {
    for id in ids.iter().skip(5) {
        let _ = env.store().read(id).await;
    }
    Ok(())
}

#[effect]
#[requires(Store)]
#[effects(Read = exactly(ids.len().saturating_sub(10).min(20)))]
async fn page_ends_too_early(ids: &[u64]) -> Result<(), String> {
    for id in ids.iter().take(29).skip(10) {
        let _ = env.store().read(id).await;
    }
    Ok(())
}

#[effect]
#[requires(Store)]
#[effects(Read = exactly(others.len().min(10)))]
async fn another_slice(ids: &[u64], others: &[u64]) -> Result<(), String> {
    for id in ids.iter().take(10) {
        let _ = env.store().read(id).await;
    }
    Ok(())
}

#[effect]
#[requires(Store)]
#[effects(Read = at_most(ids.len().min(10)))]
async fn one_more(ids: &[u64]) -> Result<(), String> {
    first_ten(ids).await?;
    env.store().read(&0).await?;
    Ok(())
}

#[effect]
#[requires(Store)]
#[effects(Read = exactly(ids.len().min(10)))]
async fn another_limit_for_the_tail(ids: &[u64]) -> Result<(), String> {
    let [_, tail @ ..] = ids else {
        return Ok(());
    };
    first_ten(tail).await
}

#[effect]
#[requires(Store)]
#[effects(Read = at_most(9), Write = exactly(ids.len()))]
async fn mixed(ids: &[u64]) -> Result<(), String> {
    for id in ids.iter().take(10) {
        let _ = env.store().read(id).await;
    }
    for id in ids {
        let _ = env.store().write(id).await;
    }
    Ok(())
}

#[effect]
#[requires(Store)]
#[effects(Read = at_most(ids.len().min(PAGE)))]
async fn another_constant(ids: &[u64]) -> Result<(), String> {
    for id in ids.iter().take(PAGE + 1) {
        env.store().read(id).await?;
    }
    Ok(())
}

#[effect]
#[requires(Store)]
#[effects(Read = at_most(PAGE))]
async fn constant_of_the_function(ids: &[u64]) -> Result<(), String> {
    const PAGE: usize = 11;
    for id in ids.iter().take(PAGE) {
        env.store().read(id).await?;
    }
    Ok(())
}

#[effect]
#[requires(Store)]
#[effects(
    on_ok(Read = exactly(ids.len().min(PAGE))),
    on_err(Read = at_most(ids.len().min(SHORT_PAGE))),
)]
async fn last_operation_can_fail(ids: &[u64]) -> Result<(), String> {
    for id in ids.iter().take(PAGE) {
        env.store().read(id).await?;
    }
    Ok(())
}

/// There are more limits than cases, and only one of them is wrong.
#[effect]
#[requires(Store)]
#[effects(Read = exactly(
    ids.len().min(3) + ids.len().saturating_sub(5).min(4) + ids.len().saturating_sub(12).min(5)
        + others.len().min(6) + others.len().saturating_sub(9).min(8)
))]
async fn many_windows(ids: &[u64], others: &[u64]) -> Result<(), String> {
    for id in ids.iter().take(3) {
        let _ = env.store().read(id).await;
    }
    for id in ids.iter().skip(5).take(4) {
        let _ = env.store().read(id).await;
    }
    for id in ids.iter().skip(12).take(5) {
        let _ = env.store().read(id).await;
    }
    for id in others.iter().take(6) {
        let _ = env.store().read(id).await;
    }
    for id in others.iter().skip(9).take(7) {
        let _ = env.store().read(id).await;
    }
    Ok(())
}

fn main() {}
