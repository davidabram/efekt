//! Parts of a slice whose lengths do not add up to what the contract says.

use efekt::effect;
use records::{Database, Error, HasDatabase, Read, User, find_first, load_users};

#[effect]
#[requires(Database)]
#[effects(Read<User> = at_most(ids.len()))]
async fn first_twice(ids: &[u64]) -> Result<(), Error> {
    let Some((first, _)) = ids.split_first() else {
        return Ok(());
    };
    env.database().load_user(*first).await?;
    load_users(ids).await?;
    Ok(())
}

#[effect]
#[requires(Database)]
#[effects(on_ok(Read<User> = exactly(ids.len())), on_err(Read<User> = at_most(ids.len())))]
async fn without_the_first(ids: &[u64]) -> Result<Vec<User>, Error> {
    load_users(&ids[1..]).await
}

#[effect]
#[requires(Database)]
#[effects(Read<User> = at_most(ids.len()))]
async fn one_more(ids: &[u64]) -> Result<(), Error> {
    find_first(ids).await?;
    if !ids.is_empty() {
        env.database().load_user(0).await?;
    }
    Ok(())
}

fn main() {}
