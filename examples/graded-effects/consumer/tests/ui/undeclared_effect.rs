//! Does not mention that a function of another crate uses the network.

use application::services::{Database, HasDatabase, HasMailer, Mailer, ServiceError};
use efekt::effect;
use effect_labels::{Email, Read, Write};

#[effect]
#[requires(Database, Mailer)]
#[effects(Read = unlimited, Write = unlimited, Email = unlimited)]
async fn activate(id: u64) -> Result<(), ServiceError> {
    application::activate_user(id).await?;
    Ok(())
}

fn main() {}
