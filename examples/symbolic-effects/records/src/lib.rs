//! Functions that access a database once for each element of a slice.
//!
//! Each contract holds for every length, including 0. Nothing counts at run time.

use std::marker::PhantomData;

use efekt::{effect, service};

/// Reads a record of some type.
pub struct Read<T>(PhantomData<T>);

/// Writes a record of some type.
pub struct Write<T>(PhantomData<T>);

/// Sends something to another computer.
pub struct Network;

/// Somebody who orders something.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct User {
    /// Identifies the user.
    pub id: u64,
    /// Whether the user wants to know about changes.
    pub is_subscribed: bool,
}

/// What a user has ordered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Order {
    /// Identifies the order.
    pub id: u64,
    /// Whether it has been paid.
    pub is_paid: bool,
}

/// Why a service fails.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// There is no such record.
    NotFound(u64),
}

/// Stores users and orders.
#[service]
pub trait Database {
    /// Loads a user.
    #[emits(Read<User>)]
    async fn load_user(&self, id: u64) -> Result<User, Error>;

    /// Loads an order.
    #[emits(Read<Order>)]
    async fn load_order(&self, id: u64) -> Result<Order, Error>;

    /// Replaces an order.
    #[emits(Write<Order>)]
    async fn save_order(&self, order: &Order) -> Result<(), Error>;
}

/// Tells users what has changed.
#[service]
pub trait Mailer {
    /// Sends a message.
    #[emits(Network)]
    async fn notify(&self, user: &User) -> Result<(), Error>;
}

/// Loads all users. If one of them is missing, the others are not loaded.
#[effect]
#[requires(Database)]
#[effects(
    on_ok(Read<User> = exactly(ids.len())),
    on_err(Read<User> = at_most(ids.len())),
)]
pub async fn load_users(ids: &[u64]) -> Result<Vec<User>, Error> {
    let mut users = Vec::with_capacity(ids.len());
    for id in ids {
        users.push(env.database().load_user(*id).await?);
    }
    Ok(users)
}

/// Finds the first user that exists, and does not look for the others.
///
/// The loop can end after one user. That is not more than `ids.len()`, because there is a user if it runs.
#[effect]
#[requires(Database)]
#[effects(Read<User> = at_most(ids.len()))]
pub async fn find_first(ids: &[u64]) -> Result<Option<User>, Error> {
    for id in ids {
        if let Ok(user) = env.database().load_user(*id).await {
            return Ok(Some(user));
        }
    }
    Ok(None)
}

/// Loads the first order, if there is one.
#[effect]
#[requires(Database)]
#[effects(Read<Order> = at_most(ids.len()))]
pub async fn load_first(ids: &[u64]) -> Result<Option<Order>, Error> {
    if ids.is_empty() {
        return Ok(None);
    }
    let order = env.database().load_order(ids[0]).await?;
    Ok(Some(order))
}

/// Notifies the users that want it, and returns how many messages could not be sent.
#[effect]
#[requires(Mailer)]
#[effects(Network = at_most(users.len()))]
pub async fn notify_subscribers(users: &[User]) -> Result<usize, Error> {
    let mut failures = 0;
    for user in users {
        if user.is_subscribed && env.mailer().notify(user).await.is_err() {
            failures += 1;
        }
    }
    Ok(failures)
}

/// Tries to load and save every order, no matter what happens to the others.
///
/// Both lengths are independent of each other, and `sources` can be longer than `targets`.
#[effect]
#[requires(Database)]
#[effects(Read<Order> = exactly(sources.len()), Write<Order> = exactly(targets.len() * 2))]
pub async fn refresh(sources: &[u64], targets: &[Order]) -> Result<usize, Error> {
    let mut found = 0;
    for index in 0..sources.len() {
        found += usize::from(env.database().load_order(sources[index]).await.is_ok());
    }
    for target in targets.iter() {
        for is_paid in [false, true] {
            let order = Order {
                is_paid,
                ..target.clone()
            };
            let _ = env.database().save_order(&order).await;
        }
    }
    Ok(found)
}

/// How many orders a page has.
pub const PAGE: usize = 20;

/// Loads the first page of orders. If one of them is missing, the others are not loaded.
///
/// A caller in another crate gets the value of [`PAGE`] with the contract, and needs no access to the constant.
#[effect]
#[requires(Database)]
#[effects(
    on_ok(Read<Order> = exactly(ids.len().min(PAGE))),
    on_err(Read<Order> = at_most(ids.len().min(PAGE))),
)]
pub async fn load_page(ids: &[u64]) -> Result<Vec<Order>, Error> {
    let mut orders = Vec::with_capacity(ids.len().min(PAGE));
    for id in ids.iter().take(PAGE) {
        orders.push(env.database().load_order(*id).await?);
    }
    Ok(orders)
}
