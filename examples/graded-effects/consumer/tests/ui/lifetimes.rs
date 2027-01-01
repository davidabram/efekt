//! Confuses two sessions, which are effects of different lifetimes in another crate.

use std::sync::atomic::AtomicU64;

use application::services::ServiceError;
use domain::{extend, extend_for as extend_often};
use efekt::effect;
use effect_labels::Extend as Renewal;

#[effect]
#[effects(Renewal<'a> = exactly(users.len() + 1))]
async fn right<'a>(first: &'a AtomicU64, users: &[u64]) -> Result<(), ServiceError> {
    let _ = extend_often(first, users).await;
    extend(first).await
}

#[effect]
#[effects(Renewal<'a> = exactly(1))]
async fn another_session<'a, 'b>(
    _first: &'a AtomicU64,
    second: &'b AtomicU64,
) -> Result<(), ServiceError> {
    extend(second).await
}

#[effect]
#[effects(Renewal<'_> = exactly(1))]
async fn its_own_session(_session: &AtomicU64) -> Result<(), ServiceError> {
    let other = AtomicU64::new(0);
    extend(&other).await
}

#[effect]
#[effects(Renewal<'a> = exactly(users.len()))]
async fn another_session_for_each_user<'a, 'b>(
    _first: &'a AtomicU64,
    second: &'b AtomicU64,
    users: &[u64],
) -> Result<(), ServiceError> {
    extend_often(second, users).await
}

fn main() {}
