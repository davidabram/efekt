//! Stored lengths, patterns and iterators that do not lead to what the contract says.

use efekt::effect;
use records::{Database, Error, HasDatabase, Order, Read, User, load_users};

#[effect]
#[requires(Database)]
#[effects(on_ok(Read<User> = exactly(ids.len())), on_err(Read<User> = at_most(ids.len())))]
async fn without_the_leader(ids: &[u64]) -> Result<(), Error> {
    let count = ids.len();
    if count == 0 {
        return Ok(());
    }
    let [_, members @ ..] = ids else {
        return Ok(());
    };
    load_users(members).await?;
    Ok(())
}

#[effect]
#[requires(Database)]
#[effects(Read<User> = exactly(ids.len()))]
async fn page_in_between(ids: &[u64]) -> Result<(), Error> {
    for id in ids.iter().take(10) {
        let _ = env.database().load_user(*id).await;
    }
    for id in ids.iter().skip(20) {
        let _ = env.database().load_user(*id).await;
    }
    Ok(())
}

#[effect]
#[requires(Database)]
#[effects(Read<Order> = at_most(10))]
async fn unknown_page(ids: &[u64], size: usize) -> Result<(), Error> {
    for id in ids.iter().take(size) {
        env.database().load_order(*id).await?;
    }
    Ok(())
}

fn main() {}
