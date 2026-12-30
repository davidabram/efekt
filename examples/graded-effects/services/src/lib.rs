//! Services, whose declarations state what each method does.
//!
//! Nothing checks these statements. They are what every contract in the other crates builds on.

use efekt::service;
pub use effect_labels as effects;
use effects::{Email, Network, Read, Write, audit};

/// A user account.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct User {
    /// The unique identifier.
    pub id: u64,
    /// Whether the account has been activated.
    pub active: bool,
}

/// A failure of a service.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ServiceError {
    /// No user has this identifier.
    NotFound(u64),
    /// The other side does not answer.
    Unavailable,
}

/// Stores users.
#[service(send)]
pub trait Database {
    /// Returns the user with this identifier.
    #[emits(Read)]
    async fn find_user(&self, id: u64) -> Result<User, ServiceError>;

    /// Stores the user, replacing any previous version.
    #[emits(Write)]
    async fn save_user(&self, user: &User) -> Result<(), ServiceError>;

    /// Returns how often the user has changed.
    #[emits(audit::Read)]
    async fn count_changes(&self, id: u64) -> Result<usize, ServiceError>;

    /// Removes users that are not in use, in an unknown number of steps.
    async fn clean_up(&self) -> Result<(), ServiceError>;
}

/// Sends messages to users.
#[service(send)]
pub trait Mailer {
    /// Sends the welcome message.
    #[emits(Email, Network)]
    async fn send_welcome(&self, user: &User) -> Result<(), ServiceError>;
}
