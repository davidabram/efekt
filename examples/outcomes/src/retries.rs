//! Requests that are repeated a limited number of times.

use efekt::{Computation, Effect, effect, grade, service};

/// Talks to another machine.
pub struct Network;

/// Reads a copy that is stored on this machine.
pub struct Cache;

/// The other machine did not answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unavailable;

/// Another machine.
#[service]
pub trait Remote {
    /// Sends one request.
    #[emits(Network)]
    async fn send(&self, key: u64) -> Result<String, Unavailable>;
}

/// Copies of previous responses.
#[service]
pub trait Copies {
    /// Returns the stored response.
    #[emits(Cache)]
    async fn find(&self, key: u64) -> Option<String>;
}

/// Sends one request. An attempt counts, whether it succeeds or not.
#[effect]
#[requires(Remote)]
#[effects(Network = exactly(1))]
pub async fn request(key: u64) -> Result<String, Unavailable> {
    env.remote().send(key).await
}

/// Sends up to three requests. It gives up only after the third one.
#[effect]
#[requires(Remote)]
#[effects(on_ok(Network = between(1, 3)), on_err(Network = exactly(3)))]
pub async fn request_with_retries(key: u64) -> Result<String, Unavailable> {
    for _ in 0..2 {
        match request(key).await {
            Ok(response) => return Ok(response),
            Err(Unavailable) => {}
        }
    }
    request(key).await
}

/// Reads the copy only if every request fails.
#[effect]
#[requires(Remote, Copies)]
#[effects(
    on_ok(Network = between(1, 3), Cache = at_most(1)),
    on_err(Network = exactly(3), Cache = exactly(1)),
)]
pub async fn request_or_copy(key: u64) -> Result<String, Unavailable> {
    match request_with_retries(key).await {
        Ok(response) => Ok(response),
        Err(error) => match env.copies().find(key).await {
            Some(copy) => Ok(copy),
            None => Err(error),
        },
    }
}

/// Requests ten keys, and stops at the first one that three requests cannot load.
#[effect]
#[requires(Remote)]
#[effects(on_ok(Network = between(10, 30)), on_err(Network = between(3, 30)))]
pub async fn request_all(first: u64) -> Result<Vec<String>, Unavailable> {
    let mut responses = Vec::new();
    for offset in 0..10 {
        responses.push(request_with_retries(first + offset).await?);
    }
    Ok(responses)
}

/// What [`request_twice`] does.
pub type Twice = grade!(on_ok(Network = between(1, 2)), on_err(Network = exactly(2)),);

/// Sends a second request if the first one fails, with combinators.
pub fn request_twice<R: HasRemote>(
    key: u64,
) -> Effect<impl Computation<R, Output = String, Error = Unavailable, Grade = Twice>> {
    request(key).or_else(move |_| request(key)).check_grade()
}
