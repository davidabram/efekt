//! Workflows that visit a limited number of elements, and say exactly how many.
//!
//! `min` is an upper limit for a length, and `saturating_sub` leaves out the first elements. Each contract holds for
//! every length, including those that are less than a limit.

use efekt::effect;
use records::{
    Database, Error, HasDatabase, HasMailer, Mailer, Network, Order, PAGE as ORDERS, Read, User,
    Write, load_page, load_users,
};

/// Limits that belong together.
#[derive(Clone, Copy, Debug)]
pub struct Limits;

impl Limits {
    /// How often an order is saved until that succeeds.
    pub const ATTEMPTS: usize = 3;
}

/// Loads the second page of orders as far as they exist.
#[effect]
#[requires(Database)]
#[effects(Read<Order> = exactly(ids.len().saturating_sub(ORDERS).min(ORDERS)))]
pub async fn next_page(ids: &[u64]) -> Result<Vec<Order>, Error> {
    let mut orders = Vec::new();
    for id in ids.iter().skip(ORDERS).take(ORDERS) {
        orders.extend(env.database().load_order(*id).await);
    }
    Ok(orders)
}

/// Loads the first ten users one by one, and passes the others on. Nobody is left out.
#[effect]
#[requires(Database)]
#[effects(Read<User> = exactly(ids.len()))]
pub async fn load_in_groups(ids: &[u64]) -> Result<Vec<User>, Error> {
    let mut users = Vec::with_capacity(ids.len());
    for id in ids.iter().take(10) {
        users.extend(env.database().load_user(*id).await);
    }
    for id in ids.iter().skip(10) {
        users.extend(env.database().load_user(*id).await);
    }
    Ok(users)
}

/// Loads a page of each list. The limits of both lists are independent of each other.
///
/// This contract has the number, and the one of `load_page` has the name of a constant.
#[effect]
#[requires(Database)]
#[effects(
    on_ok(Read<Order> = exactly(open.len().min(20) + closed.len().min(20))),
    on_err(Read<Order> = at_most(open.len().min(20) + closed.len().min(20))),
)]
pub async fn load_overview(closed: &[u64], open: &[u64]) -> Result<Vec<Order>, Error> {
    let mut orders = load_page(open).await?;
    orders.extend(load_page(closed).await?);
    Ok(orders)
}

/// Loads a page without the first order.
#[effect]
#[requires(Database)]
#[effects(
    on_ok(Read<Order> = exactly(ids.len().saturating_sub(1).min(ORDERS))),
    on_err(Read<Order> = at_most(ids.len().saturating_sub(1).min(ORDERS))),
)]
pub async fn load_older(ids: &[u64]) -> Result<Vec<Order>, Error> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let older = &ids[1..];
    load_page(older).await
}

/// Loads a page, marks each order as open and then as paid, and tells the user when that is done.
///
/// Whoever gets an error knows that there was no more than that, and maybe no message.
#[effect]
#[requires(Database, Mailer)]
#[effects(
    on_ok(
        Read<Order> = exactly(ids.len().min(ORDERS)),
        Write<Order> = exactly(ids.len().min(ORDERS) * 2),
        Network = exactly(1),
    ),
    on_err(
        Read<Order> = at_most(ids.len().min(ORDERS)),
        Write<Order> = at_most(ids.len().min(ORDERS) * 2),
        Network = at_most(1),
    ),
)]
pub async fn sync_page(user: &User, ids: &[u64]) -> Result<usize, Error> {
    for id in ids.iter().take(ORDERS) {
        let order = env.database().load_order(*id).await?;
        for is_paid in [false, true] {
            let order = Order { is_paid, ..order };
            env.database().save_order(&order).await?;
        }
    }
    env.mailer().notify(user).await?;
    Ok(ids.len().min(ORDERS))
}

/// Loads all users of a list, and saves up to ten orders in a few attempts each.
///
/// One of the limits is a constant, and the other one depends on the length of the same slice.
#[effect]
#[requires(Database)]
#[effects(
    Read<User> = at_most(ids.len()),
    Write<Order> = at_most(10 * Limits::ATTEMPTS),
)]
pub async fn open_orders(ids: &[u64]) -> Result<usize, Error> {
    let users = load_users(ids).await?;
    let mut saved = 0;
    for id in ids.iter().take(10) {
        let order = Order {
            id: *id,
            is_paid: false,
        };
        for _ in 0..Limits::ATTEMPTS {
            if env.database().save_order(&order).await.is_ok() {
                saved += 1;
                break;
            }
        }
    }
    Ok(saved.min(users.len()))
}
