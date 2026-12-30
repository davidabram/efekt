//! Awaits a function of another crate that has no contract.

use application::services::{Database, HasDatabase, ServiceError};
use efekt::effect;
use effect_labels::{Read, Write};

#[effect]
#[requires(Database)]
#[effects(Read = unlimited, Write = unlimited)]
async fn clean_up() -> Result<(), ServiceError> {
    domain::clean_up().await
}

fn main() {}
