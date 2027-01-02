//! Numbers of occurrences that no contract can have.

use efekt::{effect, service};

struct Read;

const LIMIT: usize = 10;
const SMALL: u8 = 10;
const LARGE: usize = 10_000_000_000;

#[service]
trait Store {
    #[emits(Read)]
    async fn read(&self, id: u64) -> Result<u64, String>;
}

#[service]
trait Range {
    #[emits(Read = between(LIMIT, 9))]
    async fn range(&self) -> Result<u64, String>;
}

struct Settings;

impl Settings {
    const LIMIT: usize = 10;

    #[effect]
    #[requires(Store)]
    #[effects(Read = at_most(Self::LIMIT))]
    async fn own_constant(id: u64) -> Result<u64, String> {
        env.store().read(id).await
    }
}

#[effect]
#[requires(Store)]
#[effects(Read = at_most(ids.len() - 1))]
async fn subtraction(ids: &[u64]) -> Result<u64, String> {
    env.store().read(0).await
}

#[effect]
#[requires(Store)]
#[effects(Read = at_most(ids.len().min(others.len())))]
async fn two_lengths(ids: &[u64], others: &[u64]) -> Result<u64, String> {
    env.store().read(0).await
}

#[effect]
#[requires(Store)]
#[effects(Read = at_most((ids.len() + others.len()).min(10)))]
async fn limit_of_a_sum(ids: &[u64], others: &[u64]) -> Result<u64, String> {
    env.store().read(0).await
}

#[effect]
#[requires(Store)]
#[effects(Read = at_most(10.saturating_sub(ids.len())))]
async fn fewer_for_more_elements(ids: &[u64]) -> Result<u64, String> {
    env.store().read(0).await
}

#[effect]
#[requires(Store)]
#[effects(Read = at_most((ids.len() * 2).min(LIMIT)))]
async fn constant_outside_of_a_product(ids: &[u64]) -> Result<u64, String> {
    env.store().read(0).await
}

#[effect]
#[requires(Store)]
#[effects(Read = at_most(limit))]
async fn value_of_a_parameter(limit: usize) -> Result<u64, String> {
    env.store().read(0).await
}

#[effect]
#[requires(Store)]
#[effects(Read = at_most(COUNT))]
async fn value_of_a_generic_parameter<const COUNT: usize>(id: u64) -> Result<u64, String> {
    env.store().read(id).await
}

#[effect]
#[requires(Store)]
#[effects(Read = at_most(SMALL))]
async fn another_type(id: u64) -> Result<u64, String> {
    env.store().read(id).await
}

#[effect]
#[requires(Store)]
#[effects(Read = at_most(ids.len().min(LARGE)))]
async fn too_many_digits(ids: &[u64]) -> Result<(), String> {
    Ok(())
}

mod missing {
    use super::{HasStore, Read, Store};

    #[efekt::effect]
    #[requires(Store)]
    #[effects(Read = at_most(MISSING))]
    async fn no_such_constant(id: u64) -> Result<u64, String> {
        env.store().read(id).await
    }
}

fn main() {}
