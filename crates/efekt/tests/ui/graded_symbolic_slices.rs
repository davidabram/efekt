//! Contracts about a slice, for functions that use another one.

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
#[effects(Read = exactly(ids.len()))]
async fn read_all(ids: &[u64]) -> Result<(), String> {
    for id in ids {
        let _ = env.store().read(id).await;
    }
    Ok(())
}

#[effect]
#[requires(Store)]
#[effects(Read = exactly(from.len()), Write = exactly(to.len()))]
async fn copy(from: &[u64], to: &[u64]) -> Result<(), String> {
    let _ = read_all(from).await;
    for id in to {
        let _ = env.store().write(id).await;
    }
    Ok(())
}

#[effect]
#[requires(Store)]
#[effects(Read = at_most(users.len()))]
async fn other_slice(users: &[u64], orders: &[u64]) -> Result<(), String> {
    for order in orders {
        env.store().read(order).await?;
    }
    let _ = users;
    Ok(())
}

#[effect]
#[requires(Store)]
#[effects(Read = exactly(users.len()), Write = exactly(orders.len()))]
async fn wrong_order(users: &[u64], orders: &[u64]) -> Result<(), String> {
    copy(orders, users).await
}

#[effect]
#[requires(Store)]
#[effects(Read = exactly(ids.len()))]
async fn shadowed(ids: &[u64]) -> Result<(), String> {
    let ids = &ids[1..];
    for id in ids {
        let _ = env.store().read(id).await;
    }
    Ok(())
}

#[effect]
#[requires(Store)]
#[effects(Read = exactly(ids.len()))]
async fn reassigned(ids: &[u64]) -> Result<(), String> {
    let mut rest = ids;
    rest = &rest[1..];
    read_all(rest).await
}

#[effect]
#[requires(Store)]
#[effects(Read = exactly(ids.len()))]
async fn removed_alias(ids: &[u64], others: &[u64]) -> Result<(), String> {
    let chosen = others;
    #[cfg(any())]
    let chosen = ids;
    read_all(chosen).await
}

#[effect]
#[requires(Store)]
#[effects(Read = exactly(ids.len()))]
async fn conditional_alias(ids: &[u64], others: &[u64]) -> Result<(), String> {
    let chosen = others;
    #[cfg_attr(all(), cfg(any()))]
    let chosen = ids;
    read_all(chosen).await
}

#[effect]
#[requires(Store)]
#[effects(Read = exactly(ids.len()))]
async fn exchanged_names(ids: &[u64], others: &[u64]) -> Result<(), String> {
    let (ids, others) = (others, ids);
    let _ = others;
    read_all(ids).await
}

#[effect]
#[requires(Store)]
#[effects(Read = exactly(ids.len()))]
async fn hidden_by_a_constant(ids: &[u64]) -> Result<(), String> {
    let result = read_all(ids).await;
    #[expect(non_upper_case_globals)]
    const ids: &[u64] = &[1];
    result
}

#[effect]
#[requires(Store)]
#[effects(Read = exactly(users.len()), Write = exactly(orders.len()))]
async fn same_argument_twice(users: &[u64], orders: &[u64]) -> Result<(), String> {
    let _ = users;
    copy(orders, orders).await
}

#[effect]
#[requires(Store)]
#[effects(Read = exactly(users.len()), Write = at_most(orders.len()))]
async fn one_unknown_argument(users: &[u64], orders: &[u64]) -> Result<(), String> {
    let twice = [orders, orders].concat();
    copy(users, &twice).await
}

struct Claims;

impl Iterator for Claims {
    type Item = u64;

    fn next(&mut self) -> Option<u64> {
        None
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        (1, Some(1))
    }
}

impl ExactSizeIterator for Claims {}

#[effect]
#[requires(Store)]
#[effects(Read = exactly(ids.len()))]
async fn claimed_length(ids: &[u64]) -> Result<(), String> {
    for id in Claims.take(ids.len()) {
        let _ = env.store().read(&id).await;
    }
    Ok(())
}

#[effect]
#[requires(Store)]
#[effects(Read = exactly(ids.len()))]
async fn without_the_first(ids: &[u64]) -> Result<(), String> {
    for index in 1..ids.len() {
        let _ = env.store().read(&ids[index]).await;
    }
    Ok(())
}

#[effect]
#[requires(Store)]
#[effects(Read = exactly(ids.len()))]
async fn part_of_a_slice(ids: &[u64]) -> Result<(), String> {
    for id in ids.iter().skip(1) {
        let _ = env.store().read(id).await;
    }
    Ok(())
}

trait Misleading<'a> {
    fn iter(self) -> std::slice::Iter<'a, u64>;
}

impl<'a> Misleading<'a> for *const [u64] {
    fn iter(self) -> std::slice::Iter<'a, u64> {
        [].iter()
    }
}

#[effect]
#[requires(Store)]
#[effects(Read = exactly(ids.len()))]
async fn own_method(ids: &[u64]) -> Result<(), String> {
    let ids: *const [u64] = ids;
    for id in ids.iter() {
        let _ = env.store().read(id).await;
    }
    Ok(())
}

fn second<A, B>(_: A, second: B) -> B {
    second
}

#[effect]
#[requires(Store)]
#[effects(Read = exactly(users.len()))]
async fn passed_through(users: &[u64], orders: &[u64]) -> Result<(), String> {
    second(users, read_all(orders)).await
}

#[effect]
#[requires(Store)]
#[effects(Read = exactly(users.len()), Write = exactly(orders.len()))]
async fn closure(users: &'static [u64], orders: &'static [u64]) -> Result<(), String> {
    let swapped = |users: &'static [u64], orders: &'static [u64]| copy(orders, users);
    swapped(users, orders).await
}

#[effect]
#[requires(Store)]
#[effects(Read = at_most(ids.len() * 2))]
async fn combined(ids: &[u64]) -> Result<(), String> {
    read_all(ids).and_then(|()| read_all(ids)).await
}

#[effect]
async fn without_contract(ids: &[u64]) -> Result<(), String> {
    let _ = ids;
    Ok(())
}

#[effect]
#[requires(Store)]
#[effects(Read = at_most(ids.len()))]
async fn unknown_effects(ids: &[u64]) -> Result<(), String> {
    without_contract(ids).await
}

fn main() {}
