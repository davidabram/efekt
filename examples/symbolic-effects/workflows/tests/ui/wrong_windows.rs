//! Contracts that forget what the limit of another crate is.

use efekt::effect;
use records::{Database, Error, HasDatabase, Order, PAGE, Read, load_page};

/// The constant has another value than this contract says.
#[effect]
#[requires(Database)]
#[effects(Read<Order> = at_most(ids.len().min(19)))]
async fn short_page(ids: &[u64]) -> Result<Vec<Order>, Error> {
    load_page(ids).await
}

/// The first order is missing twice.
#[effect]
#[requires(Database)]
#[effects(
    on_ok(Read<Order> = exactly(ids.len().min(PAGE))),
    on_err(Read<Order> = at_most(ids.len().min(PAGE))),
)]
async fn older_page(ids: &[u64]) -> Result<Vec<Order>, Error> {
    let [_, older @ ..] = ids else {
        return Ok(Vec::new());
    };
    load_page(older).await
}

/// Two pages are not the page of a list that is twice as long.
#[effect]
#[requires(Database)]
#[effects(Read<Order> = at_most((ids.len() * 2).min(20)))]
async fn page_twice(ids: &[u64]) -> Result<(), Error> {
    load_page(ids).await?;
    load_page(ids).await?;
    Ok(())
}

fn main() {}
