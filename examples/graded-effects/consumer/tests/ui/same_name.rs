//! Confuses two labels with the same name, which belong to the same crate.

use application::services::{Database, HasDatabase, ServiceError};
use efekt::effect;
use effect_labels::audit::Read;

#[effect]
#[requires(Database)]
#[effects(Read = at_most(1))]
async fn load(id: u64) -> Result<(), ServiceError> {
    domain::load_user(id).await?;
    Ok(())
}

fn main() {}
