//! States contracts that ignore a failed attempt, or an attempt after which there is a success.

use efekt::effect;
use outcomes::retries::{HasRemote, Network, Remote, Unavailable, request, request_with_retries};

/// The first two attempts can fail.
#[effect]
#[requires(Remote)]
#[effects(on_ok(Network = exactly(1)), on_err(Network = exactly(3)))]
async fn successful_at_once(key: u64) -> Result<String, Unavailable> {
    for _ in 0..2 {
        match request(key).await {
            Ok(response) => return Ok(response),
            Err(Unavailable) => continue,
        }
    }
    request(key).await
}

/// All three attempts fail before there is an error.
#[effect]
#[requires(Remote)]
#[effects(on_ok(Network = between(1, 3)), on_err(Network = at_most(2)))]
async fn fails_early(key: u64) -> Result<String, Unavailable> {
    for _ in 0..2 {
        match request(key).await {
            Ok(response) => return Ok(response),
            Err(Unavailable) => continue,
        }
    }
    request(key).await
}

/// The last attempt is missing.
#[effect]
#[requires(Remote)]
#[effects(on_ok(Network = between(1, 3)), on_err(Network = exactly(3)))]
async fn gives_up_early(key: u64) -> Result<String, Unavailable> {
    for _ in 0..2 {
        match request(key).await {
            Ok(response) => return Ok(response),
            Err(Unavailable) => continue,
        }
    }
    Err(Unavailable)
}

/// The caller cannot claim more than the contract of the function that it calls.
#[effect]
#[requires(Remote)]
#[effects(on_ok(Network = exactly(1)), on_err(Network = exactly(3)))]
async fn forwards(key: u64) -> Result<String, Unavailable> {
    request_with_retries(key).await
}

fn main() {}
