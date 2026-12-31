//! A `Result` in a variable has no known outcome, although nothing can change it.

use efekt::{effect, service};

struct Read;

#[service]
trait Store {
    #[emits(Read)]
    async fn read(&self) -> Result<(), ()>;
}

#[effect]
#[requires(Store)]
#[effects(on_ok(Read = exactly(4)), on_err(Read = between(1, 4)))]
async fn batch() -> Result<(), ()> {
    for _ in 0..4 {
        env.store().read().await?;
    }
    Ok(())
}

#[effect]
#[requires(Store)]
#[effects(on_ok(Read = exactly(4)), on_err(Read = between(1, 4)))]
async fn stored() -> Result<(), ()> {
    let result = batch().await;
    result
}

#[effect]
#[requires(Store)]
#[effects(on_ok(Read = exactly(4)), on_err(Read = between(1, 4)))]
async fn stored_try() -> Result<(), ()> {
    let result = batch().await;
    Ok(result?)
}

fn main() {}
