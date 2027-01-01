//! Services that count how often they are used.

use std::cell::Cell;

use records::{Database, Error, Mailer, Order, User};

/// Knows every record except for those with the identifier 404.
#[derive(Debug, Default)]
pub struct Counter {
    users: Cell<usize>,
    orders: Cell<usize>,
    writes: Cell<usize>,
    messages: Cell<usize>,
}

impl Counter {
    /// The number of loaded users, loaded orders, saved orders and messages.
    #[must_use]
    pub fn counts(&self) -> [usize; 4] {
        [&self.users, &self.orders, &self.writes, &self.messages].map(Cell::get)
    }
}

fn count(counter: &Cell<usize>, id: u64) -> Result<(), Error> {
    counter.set(counter.get() + 1);
    if id == 404 {
        Err(Error::NotFound(id))
    } else {
        Ok(())
    }
}

impl Database for Counter {
    async fn load_user(&self, id: u64) -> Result<User, Error> {
        count(&self.users, id)?;
        Ok(User {
            id,
            is_subscribed: true,
        })
    }

    async fn load_order(&self, id: u64) -> Result<Order, Error> {
        count(&self.orders, id)?;
        Ok(Order { id, is_paid: false })
    }

    async fn save_order(&self, order: &Order) -> Result<(), Error> {
        count(&self.writes, order.id)
    }
}

impl Mailer for Counter {
    async fn notify(&self, user: &User) -> Result<(), Error> {
        count(&self.messages, user.id)
    }
}
