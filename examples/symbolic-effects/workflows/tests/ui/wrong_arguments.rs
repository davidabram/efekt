//! Workflows that misjudge what a contract of another crate means for their own slices.

use efekt::effect;
use records::{Database, Error, HasDatabase, Order, Read, User, Write, load_users, refresh};

#[effect]
#[requires(Database)]
#[effects(Read<User> = at_most(admins.len() + guests.len()))]
async fn one_group_twice(admins: &[u64], guests: &[u64]) -> Result<(), Error> {
    load_users(guests).await?;
    load_users(guests).await?;
    Ok(())
}

#[effect]
#[requires(Database)]
#[effects(Read<Order> = exactly(orders.len()), Write<Order> = exactly(ids.len() * 2))]
async fn exchanged(orders: &[Order], ids: &[u64]) -> Result<usize, Error> {
    refresh(ids, orders).await
}

#[effect]
#[requires(Database)]
#[effects(Read<User> = at_most(ids.len()))]
async fn another_slice(ids: &[u64]) -> Result<Vec<User>, Error> {
    let mut ids = ids.to_vec();
    ids.push(1);
    load_users(&ids).await
}

fn main() {}
