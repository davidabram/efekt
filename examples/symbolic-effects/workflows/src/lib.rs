//! Workflows that know the functions of the other crate only through their contracts.
//!
//! The parameters have other names and another order here. What a contract says about a length is replaced
//! by the argument at that position.

pub mod counter;
pub mod pages;
pub mod windows;

use efekt::{Environment, effect};
use records::{
    Database, Error, HasDatabase, HasMailer, Mailer, Network, Order, Read, User, Write, find_first,
    load_first, load_users, notify_subscribers, refresh,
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

/// Loads the first user on its own, and passes the other ones to a function of the other crate.
///
/// The head and the tail together are as long as the whole slice.
#[effect]
#[requires(Database)]
#[effects(
    on_ok(Read<User> = exactly(ids.len())),
    on_err(Read<User> = at_most(ids.len())),
)]
pub async fn load_leader(ids: &[u64]) -> Result<Vec<User>, Error> {
    let Some((leader, members)) = ids.split_first() else {
        return Ok(Vec::new());
    };
    let mut users = Vec::with_capacity(ids.len());
    users.push(env.database().load_user(*leader).await?);
    users.extend(load_users(members).await?);
    Ok(users)
}

/// Loads each user once, although the slice is divided.
#[effect]
#[requires(Database)]
#[effects(
    on_ok(Read<User> = exactly(ids.len())),
    on_err(Read<User> = at_most(ids.len())),
)]
pub async fn load_halves(ids: &[u64]) -> Result<Vec<User>, Error> {
    if ids.len() <= 2 {
        return load_users(ids).await;
    }
    let (first, others) = ids.split_at(2);
    let mut users = load_users(first).await?;
    users.extend(load_users(others).await?);
    Ok(users)
}

/// Looks for a user, and does without the first identifier, which must exist.
///
/// Without one, `&ids[1..]` panics before anything is loaded.
#[effect]
#[requires(Database)]
#[effects(Read<User> = at_most(ids.len()), Read<Order> = at_most(1))]
pub async fn find_other(ids: &[u64]) -> Result<Option<User>, Error> {
    load_first(&ids[..1]).await?;
    find_first(&ids[1..]).await
}

/// Loads the users of a group with a fixed size, and then those in a vector.
#[effect]
#[requires(Database)]
#[effects(
    on_ok(Read<User> = exactly(board.len() + members.len())),
    on_err(Read<User> = at_most(board.len() + members.len())),
)]
pub async fn load_club(board: [u64; 3], members: Vec<u64>) -> Result<Vec<User>, Error> {
    let mut users = load_users(&board).await?;
    users.extend(load_users(&members).await?);
    Ok(users)
}

/// An environment that supplies both services.
#[derive(Debug, Default, Environment)]
pub struct Env<S> {
    /// Implements both of them.
    #[provides(Database, Mailer)]
    pub services: S,
}
