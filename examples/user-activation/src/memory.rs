use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;

use crate::{Database, DatabaseError, Mailer, MailerError, User};

/// A [`Database`] that keeps users in memory and counts how often it is used.
#[derive(Debug, Default)]
pub struct InMemoryDatabase {
    users: RefCell<BTreeMap<u64, (String, bool)>>,
    operations: Cell<usize>,
}

impl InMemoryDatabase {
    /// Creates a database that contains `users`.
    pub fn new(users: impl IntoIterator<Item = User>) -> Self {
        let users = users
            .into_iter()
            .map(|user| (user.id, (user.email, user.active)))
            .collect();
        Self {
            users: RefCell::new(users),
            operations: Cell::new(0),
        }
    }

    /// Returns whether the user exists and is active.
    pub fn is_active(&self, id: u64) -> bool {
        self.users
            .borrow()
            .get(&id)
            .is_some_and(|(_, active)| *active)
    }

    /// Returns how many operations the database has performed.
    pub fn operations(&self) -> usize {
        self.operations.get()
    }
}

impl Database for InMemoryDatabase {
    async fn find_user(&self, id: u64) -> Result<User, DatabaseError> {
        self.operations.update(|count| count + 1);
        self.users
            .borrow()
            .get(&id)
            .map(|(email, active)| User {
                id,
                email: email.clone(),
                active: *active,
            })
            .ok_or(DatabaseError::NotFound(id))
    }

    async fn save_user(&self, user: &User) -> Result<(), DatabaseError> {
        self.operations.update(|count| count + 1);
        self.users
            .borrow_mut()
            .insert(user.id, (user.email.clone(), user.active));
        Ok(())
    }
}

/// A [`Mailer`] that records recipients instead of sending messages.
#[derive(Debug, Default)]
pub struct RecordingMailer {
    recipients: RefCell<Vec<String>>,
}

impl RecordingMailer {
    /// Returns the recipients in the order in which they were welcomed.
    pub fn recipients(&self) -> Vec<String> {
        self.recipients.borrow().clone()
    }
}

impl Mailer for RecordingMailer {
    async fn send_welcome(&self, user: &User) -> Result<(), MailerError> {
        self.recipients.borrow_mut().push(user.email.clone());
        Ok(())
    }
}
