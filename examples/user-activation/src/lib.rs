//! A user activation workflow that consumes `efekt` as an external crate would.

mod domain;
mod effects;
mod memory;
mod services;

pub use domain::{ActivationError, DatabaseError, MailerError, User};
pub use effects::{activate_user, activate_user_then, load_user, save_user, send_welcome};
pub use memory::{InMemoryDatabase, RecordingMailer};
pub use services::{Database, DatabaseKey, Env, HasDatabase, HasMailer, Mailer, MailerKey};

#[cfg(doctest)]
#[doc = include_str!("../../../README.md")]
struct Readme;
