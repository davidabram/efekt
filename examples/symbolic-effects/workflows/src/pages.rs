//! Workflows that store the length of a slice, match on it, or visit only some of the elements.
//!
//! Nothing in a contract mentions how a function finds out what it needs. So callers do not notice whether a
//! function uses an index, a pattern or an iterator.

use efekt::effect;
use records::{Database, Error, HasDatabase, Order, Read, User, load_users};

/// How many orders a page shows.
pub const PAGE: usize = 10;

/// Loads the first page of orders. The contract does not depend on a length, because `take` limits the iterations.
#[effect]
#[requires(Database)]
#[effects(Read<Order> = at_most(PAGE))]
pub async fn first_page(ids: &[u64]) -> Result<Vec<Order>, Error> {
    let mut orders = Vec::with_capacity(PAGE);
    for id in ids.iter().take(PAGE) {
        orders.push(env.database().load_order(*id).await?);
    }
    Ok(orders)
}

/// Loads the ten orders after the first ten, and numbers them.
#[effect]
#[requires(Database)]
#[effects(Read<Order> = at_most(10))]
pub async fn second_page(ids: &[u64]) -> Result<Vec<(usize, Order)>, Error> {
    let mut orders = Vec::with_capacity(PAGE);
    for (number, id) in ids.iter().enumerate().skip(10).take(10) {
        orders.push((number, env.database().load_order(*id).await?));
    }
    Ok(orders)
}

/// Loads the first ten users, and the others in reverse. Together, the loops visit each of them once.
#[effect]
#[requires(Database)]
#[effects(Read<User> = exactly(ids.len()))]
pub async fn load_latest_last(ids: &[u64]) -> Result<Vec<User>, Error> {
    let mut users = Vec::with_capacity(ids.len());
    for id in ids.iter().take(10) {
        users.extend(env.database().load_user(*id).await);
    }
    for id in ids.iter().skip(10).rev() {
        users.extend(env.database().load_user(*id).await);
    }
    Ok(users)
}

/// Loads the first user again, if there is one. The variables are evaluated once, and stand for the same length.
#[effect]
#[requires(Database)]
#[effects(Read<User> = at_most(ids.len()))]
pub async fn refresh_first(ids: &[u64], is_outdated: bool) -> Result<Option<User>, Error> {
    let count = ids.len();
    let can_load = count > 0 && is_outdated;
    if can_load {
        return env.database().load_user(ids[0]).await.map(Some);
    }
    Ok(None)
}

/// Loads all users of a small group, but only three of a larger one.
#[effect]
#[requires(Database)]
#[effects(Read<User> = at_most(ids.len()))]
pub async fn preview(ids: &[u64]) -> Result<Vec<User>, Error> {
    match ids.len() {
        0 => Ok(Vec::new()),
        1..=3 => load_users(ids).await,
        _ => load_users(&ids[..3]).await,
    }
}

/// Loads the first and the last user before the others.
#[effect]
#[requires(Database)]
#[effects(
    on_ok(Read<User> = exactly(ids.len())),
    on_err(Read<User> = at_most(ids.len())),
)]
pub async fn load_ends_first(ids: &[u64]) -> Result<Vec<User>, Error> {
    match ids {
        [] => Ok(Vec::new()),
        [only] => {
            let user = env.database().load_user(*only).await?;
            Ok(vec![user])
        }
        [first, others @ .., last] => {
            let mut users = Vec::with_capacity(ids.len());
            users.push(env.database().load_user(*first).await?);
            users.push(env.database().load_user(*last).await?);
            users.extend(load_users(others).await?);
            Ok(users)
        }
    }
}

/// Loads a leader, and passes the others to the function of another crate.
#[effect]
#[requires(Database)]
#[effects(
    on_ok(Read<User> = exactly(ids.len())),
    on_err(Read<User> = at_most(ids.len())),
)]
pub async fn load_team(ids: &[u64]) -> Result<Vec<User>, Error> {
    let count = ids.len();
    if count == 0 {
        return Ok(Vec::new());
    }
    let [leader, members @ ..] = ids else {
        return Ok(Vec::new());
    };
    let mut users = Vec::with_capacity(count);
    users.push(env.database().load_user(*leader).await?);
    users.extend(load_users(members).await?);
    Ok(users)
}
