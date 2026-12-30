//! Promises more than a function of another crate does.

use application::services::{Database, HasDatabase, ServiceError};
use efekt::effect;
use effect_labels::Read;

#[effect]
#[requires(Database)]
#[effects(Read = exactly(2))]
async fn load_pair(first: u64, second: u64) -> Result<(), ServiceError> {
    domain::load_pair(first, second).await?;
    Ok(())
}

fn main() {}
