use crate::{DatabaseError, MailerError, User};

/// Stores users.
#[expect(async_fn_in_trait, reason = "effects do not require `Send` futures")]
pub trait Database {
    /// Returns the user with this identifier.
    async fn find_user(&self, id: u64) -> Result<User, DatabaseError>;

    /// Stores the user, replacing any previous version.
    async fn save_user(&self, user: &User) -> Result<(), DatabaseError>;
}

/// Sends messages to users.
#[expect(async_fn_in_trait, reason = "effects do not require `Send` futures")]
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

/// An environment that supplies a [`Mailer`].
pub trait HasMailer {
    /// The implementation it supplies.
    type Mailer: Mailer;

    /// Borrows the mailer.
    fn mailer(&self) -> &Self::Mailer;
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
