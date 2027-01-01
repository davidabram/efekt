//! Contracts with numbers that the compiler cannot check.

use efekt::{effect, grade, service};

struct Read;

#[effect]
#[effects(Read = exactly(orders.len()))]
async fn unknown(ids: &[u64]) -> Result<(), String> {
    Ok(())
}

#[effect]
#[effects(Read = exactly(ids.len()))]
async fn mutable(mut ids: &[u64]) -> Result<(), String> {
    Ok(())
}

#[effect]
#[effects(Read = exactly(ids.len()))]
async fn queue(ids: &std::collections::VecDeque<u64>) -> Result<(), String> {
    Ok(())
}

#[effect]
#[effects(Read = exactly(ids.len()))]
async fn exclusive(ids: &mut [u64]) -> Result<(), String> {
    Ok(())
}

#[effect]
#[effects(Read = exactly(ids.len()))]
async fn conditional(#[cfg(all())] ids: &[u64]) -> Result<(), String> {
    Ok(())
}

#[effect]
#[effects(Read = exactly(ids.len()))]
async fn unnamed_type(ids: &[u64], filter: impl Fn(u64) -> bool) -> Result<(), String> {
    Ok(())
}

#[effect]
#[effects(Read = exactly(ids.len() * others.len()))]
async fn product(ids: &[u64], others: &[u64]) -> Result<(), String> {
    Ok(())
}

#[effect]
#[effects(Read = exactly(ids.len() - 1))]
async fn difference(ids: &[u64]) -> Result<(), String> {
    Ok(())
}

#[effect]
#[effects(Read = exactly(ids.len() / 2))]
async fn quotient(ids: &[u64]) -> Result<(), String> {
    Ok(())
}

#[effect]
#[effects(Read = exactly(ids.iter().len()))]
async fn part(ids: &[u64]) -> Result<(), String> {
    Ok(())
}

#[effect]
#[effects(Read = exactly(ids.count()))]
async fn another_method(ids: &[u64]) -> Result<(), String> {
    Ok(())
}

#[effect]
#[effects(Read = at_most(limit))]
async fn value(limit: u64) -> Result<(), String> {
    Ok(())
}

#[effect]
#[effects(Read = between(1, ids.len()))]
async fn empty(ids: &[u64]) -> Result<(), String> {
    Ok(())
}

#[effect]
#[effects(Read = at_most(ids.len() * 18446744073709551615 + ids.len()))]
async fn too_large(ids: &[u64]) -> Result<(), String> {
    Ok(())
}

type Contract = grade!(Read = exactly(ids.len()));

#[service]
trait Store {
    #[emits(Read = exactly(ids.len()))]
    async fn read_all(&self, ids: &[u64]) -> Result<(), String>;
}

fn main() {}
