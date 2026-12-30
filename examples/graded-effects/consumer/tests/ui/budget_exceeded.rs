//! Sends two emails through a function that is three crates away from the service.

use application::services::{Database, HasDatabase, HasMailer, Mailer, ServiceError};
use efekt::effect;
use effect_labels::{Email, Network, Read, Write};

#[effect]
#[requires(Database, Mailer)]
#[effects(Read = unlimited, Write = unlimited, Email = at_most(1), Network = at_most(2))]
async fn activate_both(first: u64, second: u64) -> Result<(), ServiceError> {
    application::activate_user(first).await?;
    application::activate_user(second).await?;
    Ok(())
}

fn main() {}
