//! Runs a workflow and shows that it stays within its budget.

use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use application::services::{Database, Mailer, ServiceError, User};
use application::{Env, activate_user, compare, copy_user, load_two_batches};
use pollster::block_on;

/// Keeps users in memory, and counts how often they are accessed.
#[derive(Default)]
struct Memory {
    users: Mutex<Vec<User>>,
    reads: AtomicUsize,
    writes: AtomicUsize,
}

impl Database for Memory {
    async fn find_user(&self, id: u64) -> Result<User, ServiceError> {
        self.reads.fetch_add(1, Ordering::Relaxed);
        let users = self.users.lock().unwrap();
        let user = users.iter().rfind(|user| user.id == id);
        user.cloned().ok_or(ServiceError::NotFound(id))
    }

    async fn save_user(&self, user: &User) -> Result<(), ServiceError> {
        self.writes.fetch_add(1, Ordering::Relaxed);
        self.users.lock().unwrap().push(user.clone());
        Ok(())
    }

    async fn count_changes(&self, id: u64) -> Result<usize, ServiceError> {
        let users = self.users.lock().unwrap();
        Ok(users.iter().filter(|user| user.id == id).count() - 1)
    }

    async fn clean_up(&self) -> Result<(), ServiceError> {
        self.users.lock().unwrap().clear();
        Ok(())
    }
}

/// Prints messages instead of sending them.
struct Console;

impl Mailer for Console {
    async fn send_welcome(&self, user: &User) -> Result<(), ServiceError> {
        println!("welcome, user {}!", user.id);
        Ok(())
    }
}

fn main() -> Result<(), ServiceError> {
    let env = Env {
        database: Memory::default(),
        mailer: Console,
    };
    let user = User {
        id: 1,
        active: false,
    };
    env.database.users.lock().unwrap().push(user);

    let user = block_on(activate_user(1).run_with(&env))?;
    println!("activated {user:?}");
    block_on(copy_user(1, 2).run_with(&env))?;
    let (active, changes) = block_on(compare(1, 2).run_with(&env))?;
    println!("both active: {active}, changes: {changes}");

    let users = block_on(load_two_batches(1).run_with(&env))?;
    println!("{} users", users.len());

    let reads = env.database.reads.load(Ordering::Relaxed);
    let writes = env.database.writes.load(Ordering::Relaxed);
    println!("{reads} reads, {writes} writes");
    Ok(())
}
