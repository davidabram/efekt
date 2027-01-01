//! Attempts to declare the variables that stand for the lengths of slices.

use efekt::{effect, service};

struct Read;

#[service]
trait Store {
    #[emits(Read)]
    async fn read(&self, id: &u64) -> Result<u64, String>;
}

#[effect]
#[requires(Store)]
#[effects(Read = exactly(users.len()))]
async fn variable(users: &[u64], orders: &[u64]) -> Result<(), String> {
    let __efekt_length_orders = __efekt_length_users;
    for order in orders {
        let _ = env.store().read(order).await;
    }
    Ok(())
}

#[effect]
#[requires(Store)]
#[effects(Read = exactly(users.len()))]
async fn raw_variable(users: &[u64], orders: &[u64]) -> Result<(), String> {
    match users {
        r#__efekt_length_orders => {
            for order in orders {
                let _ = env.store().read(order).await;
            }
        }
    }
    Ok(())
}

macro_rules! rename {
    ($old:ident as $new:ident in $body:block) => {
        match $old {
            $new => $body,
        }
    };
}

#[effect]
#[requires(Store)]
#[effects(Read = exactly(users.len()))]
async fn within_a_macro(users: &[u64], orders: &[u64]) -> Result<(), String> {
    let _ = orders;
    rename!(__efekt_length_users as other in { drop(other) });
    Ok(())
}

#[effect]
#[requires(Store)]
#[effects(Read = exactly(users.len()))]
async fn parameter(users: &[u64], __efekt_length_orders: u8) -> Result<(), String> {
    let orders = &users[1..];
    for order in orders {
        let _ = env.store().read(order).await;
    }
    Ok(())
}

fn main() {}
