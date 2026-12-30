use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use crate::{Database, DatabaseError, Mailer, MailerError, User};

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A [`Database`] that keeps users in memory and counts how often it is used.
///
/// It is `Sync`, so that several tasks can share it.
#[derive(Debug, Default)]
pub struct InMemoryDatabase {
    users: Mutex<BTreeMap<u64, (String, bool)>>,
    operations: AtomicUsize,
}

impl InMemoryDatabase {
    /// Creates a database that contains `users`.
    pub fn new(users: impl IntoIterator<Item = User>) -> Self {
        let users = users
            .into_iter()
            .map(|user| (user.id, (user.email, user.active)))
            .collect();
        Self {
            users: Mutex::new(users),
            operations: AtomicUsize::new(0),
        }
    }

    /// Returns whether the user exists and is active.
    pub fn is_active(&self, id: u64) -> bool {
        lock(&self.users)
            .get(&id)
            .is_some_and(|(_, active)| *active)
    }

    /// Returns how many operations the database has performed.
    pub fn operations(&self) -> usize {
        self.operations.load(Ordering::Relaxed)
    }
}

impl Database for InMemoryDatabase {
    async fn find_user(&self, id: u64) -> Result<User, DatabaseError> {
        self.operations.fetch_add(1, Ordering::Relaxed);
        lock(&self.users)
            .get(&id)
            .map(|(email, active)| User {
                id,
                email: email.clone(),
                active: *active,
            })
            .ok_or(DatabaseError::NotFound(id))
    }

    async fn save_user(&self, user: &User) -> Result<(), DatabaseError> {
        self.operations.fetch_add(1, Ordering::Relaxed);
        lock(&self.users).insert(user.id, (user.email.clone(), user.active));
        Ok(())
    }
}

/// A [`Mailer`] that records recipients instead of sending messages.
#[derive(Debug, Default)]
pub struct RecordingMailer {
    recipients: Mutex<Vec<String>>,
}

impl RecordingMailer {
    /// Returns the recipients in the order in which they were welcomed.
    pub fn recipients(&self) -> Vec<String> {
        lock(&self.recipients).clone()
    }
}

impl Mailer for RecordingMailer {
    async fn send_welcome(&self, user: &User) -> Result<(), MailerError> {
        lock(&self.recipients).push(user.email.clone());
        Ok(())
    }
}
