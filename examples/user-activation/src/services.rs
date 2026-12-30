use efekt::{Environment, service};

use crate::{DatabaseError, MailerError, User};

/// Stores users.
///
/// It does not promise that its futures are `Send`. An implementation may therefore be local, and
/// the compiler decides for each environment whether a workflow is `Send`.
#[service]
pub trait Database {
    /// Returns the user with this identifier.
    async fn find_user(&self, id: u64) -> Result<User, DatabaseError>;

    /// Stores the user, replacing any previous version.
    async fn save_user(&self, user: &User) -> Result<(), DatabaseError>;
}

/// Sends messages to users.
///
/// Like [`Database`], it permits local implementations.
#[service]
pub trait Mailer {
    /// Sends the welcome message.
    async fn send_welcome(&self, user: &User) -> Result<(), MailerError>;
}

/// An environment that supplies each service whose field implements it.
///
/// `Env { database, mailer: () }` supplies only a database.
#[derive(Debug, Default, Environment)]
pub struct Env<D, M> {
    /// The database.
    #[provides(Database)]
    pub database: D,
    /// The mailer.
    #[provides(Mailer)]
    pub mailer: M,
}
