use std::sync::Arc;

use crate::{DatabaseError, MailerError, User};

/// Stores users.
///
/// An `async fn` does not promise that its future is `Send`. An implementation may therefore be
/// local, and the compiler decides for each environment whether a workflow is `Send`.
#[expect(async_fn_in_trait, reason = "implementations may be local")]
pub trait Database {
    /// Returns the user with this identifier.
    async fn find_user(&self, id: u64) -> Result<User, DatabaseError>;

    /// Stores the user, replacing any previous version.
    async fn save_user(&self, user: &User) -> Result<(), DatabaseError>;
}

/// Sends messages to users.
///
/// Like [`Database`], it permits local implementations.
#[expect(async_fn_in_trait, reason = "implementations may be local")]
pub trait Mailer {
    /// Sends the welcome message.
    async fn send_welcome(&self, user: &User) -> Result<(), MailerError>;
}

/// An environment that supplies a [`Database`].
pub trait HasDatabase {
    /// The implementation it supplies.
    type Database: Database;

    /// Borrows the database.
    fn database(&self) -> &Self::Database;
}

impl<T: HasDatabase> HasDatabase for &T {
    type Database = T::Database;

    fn database(&self) -> &T::Database {
        T::database(self)
    }
}

impl<T: HasDatabase> HasDatabase for Arc<T> {
    type Database = T::Database;

    fn database(&self) -> &T::Database {
        T::database(self)
    }
}

/// An environment that supplies a [`Mailer`].
pub trait HasMailer {
    /// The implementation it supplies.
    type Mailer: Mailer;

    /// Borrows the mailer.
    fn mailer(&self) -> &Self::Mailer;
}

impl<T: HasMailer> HasMailer for &T {
    type Mailer = T::Mailer;

    fn mailer(&self) -> &T::Mailer {
        T::mailer(self)
    }
}

impl<T: HasMailer> HasMailer for Arc<T> {
    type Mailer = T::Mailer;

    fn mailer(&self) -> &T::Mailer {
        T::mailer(self)
    }
}

/// An environment that supplies each service whose field implements it.
///
/// `Env { database, mailer: () }` supplies only a database.
#[derive(Debug, Default)]
pub struct Env<D, M> {
    /// The database.
    pub database: D,
    /// The mailer.
    pub mailer: M,
}

impl<D: Database, M> HasDatabase for Env<D, M> {
    type Database = D;

    fn database(&self) -> &D {
        &self.database
    }
}

impl<D, M: Mailer> HasMailer for Env<D, M> {
    type Mailer = M;

    fn mailer(&self) -> &M {
        &self.mailer
    }
}
