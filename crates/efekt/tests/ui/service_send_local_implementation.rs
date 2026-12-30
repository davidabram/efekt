use std::cell::Cell;
use std::rc::Rc;

use efekt::service;

#[service(send)]
trait Database {
    async fn find(&self, id: u64) -> u64;
}

struct LocalFuture;

impl Database for LocalFuture {
    async fn find(&self, id: u64) -> u64 {
        let id = Rc::new(id);
        std::future::ready(()).await;
        *id
    }
}

struct LocalState(Cell<u64>);

impl Database for LocalState {
    fn find(&self, id: u64) -> impl Future<Output = u64> + Send {
        std::future::ready(id + self.0.get())
    }
}

fn main() {}
