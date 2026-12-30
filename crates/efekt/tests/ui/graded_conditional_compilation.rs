//! Code that the compiler removes cannot keep an effect from occurring.

use efekt::{effect, service};

struct Read;

#[service]
trait Database {
    #[emits(Read)]
    async fn read(&self) -> Result<u32, ()>;
}

#[effect]
#[requires(Database)]
#[effects()]
async fn returns_in_another_configuration() -> Result<u32, ()> {
    #[r#cfg(any())]
    return Ok(0);
    env.database().read().await
}

#[effect]
#[requires(Database)]
#[effects()]
async fn returns_in_an_attribute_of_another_configuration() -> Result<u32, ()> {
    #[r#cfg_attr(all(), r#cfg(any()))]
    return Ok(0);
    env.database().read().await
}

#[effect]
#[requires(Database)]
#[effects()]
async fn returns_in_a_condition_of_another_configuration() -> Result<u32, ()> {
    #[cfg(any())]
    let _ = if return Ok(0) { 1 } else { 2 };
    env.database().read().await
}

fn main() {}
