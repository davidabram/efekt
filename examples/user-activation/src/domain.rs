/// A user account. It is deliberately not `Clone`.
#[derive(Debug, PartialEq, Eq)]
pub struct User {
    /// The unique identifier.
    pub id: u64,
    /// The address that receives the welcome message.
    pub email: String,
    /// Whether the account has been activated.
    pub active: bool,
}

/// A failure of a [`Database`](crate::Database).
#[derive(Debug, PartialEq, Eq)]
pub enum DatabaseError {
    /// No user has this identifier.
    NotFound(u64),
}

/// A failure of a [`Mailer`](crate::Mailer).
#[derive(Debug, PartialEq, Eq)]
pub enum MailerError {
    /// The address was rejected.
    Rejected(String),
}

/// A failure of [`activate_user`](crate::activate_user).
#[derive(Debug, PartialEq, Eq)]
pub enum ActivationError {
    /// The user could not be loaded or saved.
    Database(DatabaseError),
    /// The welcome message could not be sent.
    Mailer(MailerError),
    /// The user is already active.
    AlreadyActive(u64),
}

impl From<DatabaseError> for ActivationError {
    fn from(error: DatabaseError) -> Self {
        Self::Database(error)
    }
}

impl From<MailerError> for ActivationError {
    fn from(error: MailerError) -> Self {
        Self::Mailer(error)
    }
}
