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

#[effect]
#[requires(Database)]
#[effects(on_ok(), on_err())]
async fn returns_before_a_stored_result_in_another_configuration() -> Result<u32, ()> {
    #[cfg(any())]
    return Ok(0);
    let result = idle().await;
    if result.is_ok() {}
    env.database().read().await.ok();
    result
}

/// The function continues only with an error, but it does continue.
#[effect]
#[requires(Database)]
#[effects(on_ok(Read = exactly(0)), on_err(Read = exactly(0)))]
async fn continues_with_an_error(is_first: bool) -> Result<u32, ()> {
    let result = if is_first {
        #[cfg(all())]
        return Ok(0);
        Ok(1)
    } else {
        Err(())
    };
    env.database().read().await.ok();
    result
}

/// The function continues only with a success, but it does continue.
#[effect]
#[requires(Database)]
#[effects(on_ok(Read = exactly(0)), on_err(Read = exactly(0)))]
async fn continues_with_a_success(is_first: bool) -> Result<u32, ()> {
    let result = if is_first {
        #[cfg(all())]
        return Ok(0);
        Err(())
    } else {
        Ok(1)
    };
    env.database().read().await.ok();
    result
}

#[effect]
#[effects()]
async fn idle() -> Result<u32, ()> {
    Ok(1)
}

fn main() {}
