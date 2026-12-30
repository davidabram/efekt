use efekt::service;

#[service(send)]
trait Store {
    async fn save(&self, #[deny(unused_variables)] key: u64) {}
}

fn main() {}
