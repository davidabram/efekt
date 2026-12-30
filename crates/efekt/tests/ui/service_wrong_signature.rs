use efekt::service;

#[service]
trait Database {
    async fn find(&self, id: u64) -> u64;
}

struct Wrong;

impl Database for Wrong {
    async fn find(&self, id: &str) -> u64 {
        id.len() as u64
    }
}

fn main() {}
