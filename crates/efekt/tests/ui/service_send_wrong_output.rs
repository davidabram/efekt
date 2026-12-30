use efekt::service;

#[service(send)]
pub trait Database {
    async fn find(&self, id: u64) -> Result<String, String> {
        if id == 0 {
            return Err(id);
        }
        Ok(id)
    }
}

fn main() {}
