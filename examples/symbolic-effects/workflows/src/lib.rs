//! Workflows that know the functions of the other crate only through their contracts.
//!
//! The parameters have other names and another order here. What a contract says about a length is replaced
//! by the argument at that position.

pub mod counter;

use efekt::{Environment, effect};
use records::{
    Database, Error, HasDatabase, HasMailer, Mailer, Network, Order, Read, User, Write, load_users,
    notify_subscribers, refresh,
};

/// Loads two groups of users, and the first one once more.
#[effect]
#[requires(Database)]
#[effects(
    on_ok(Read<User> = exactly(admins.len() * 2 + guests.len())),
    on_err(Read<User> = at_most(2 * admins.len() + guests.len())),
)]
pub async fn load_groups(admins: &[u64], guests: &[u64]) -> Result<Vec<User>, Error> {
    let mut users = load_users(admins).await?;
    users.extend(load_users(guests).await?);
    users.extend(load_users(admins).await?);
    Ok(users)
}

/// Passes the arguments on in the other order.
#[effect]
#[requires(Database)]
#[effects(Read<Order> = exactly(ids.len()), Write<Order> = exactly(orders.len() + orders.len()))]
pub async fn refresh_orders(orders: &[Order], ids: &[u64]) -> Result<usize, Error> {
    refresh(ids, orders).await
}

/// Loads each order, pays it in up to three attempts, and sends at most one message for each and one more.
#[effect]
#[requires(Database, Mailer)]
#[effects(
    Read<User> = exactly(1),
    Read<Order> = at_most(ids.len()),
    Write<Order> = at_most(ids.len() * 3),
    Network = at_most(ids.len() + 1),
)]
pub async fn pay(user: u64, ids: &[u64]) -> Result<usize, Error> {
    let user = env.database().load_user(user).await?;
    let mut paid = 0;
    for id in ids {
        let order = env.database().load_order(*id).await?;
        if order.is_paid {
            continue;
        }
        for _ in 0..3 {
            let order = Order {
                is_paid: true,
                ..order
            };
            if env.database().save_order(&order).await.is_ok() {
                paid += 1;
                break;
            }
        }
        if user.is_subscribed {
            env.mailer().notify(&user).await?;
        }
    }
    env.mailer().notify(&user).await?;
    Ok(paid)
}

/// Notifies users, and then some of them again. No number limits how long a part of a slice is.
#[effect]
#[requires(Mailer)]
#[effects(Network = unlimited, Read<User> = at_most(users.len()))]
pub async fn remind(users: &[User]) -> Result<usize, Error> {
    let failures = notify_subscribers(users).await?;
    Ok(failures + notify_subscribers(&users[users.len() / 2..]).await?)
}

/// An environment that supplies both services.
#[derive(Debug, Default, Environment)]
pub struct Env<S> {
    /// Implements both of them.
    #[provides(Database, Mailer)]
    pub services: S,
}
