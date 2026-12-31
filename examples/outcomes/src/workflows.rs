//! Workflows that keep the result of an operation in a variable, and look at it later.
//!
//! Each contract states exactly what happens before a success and before an error. That depends on the
//! result that the variable holds, even if other operations follow before the function looks at it.

use efekt::{effect, service};

use crate::retries::{HasRemote, Remote, Unavailable};
use crate::transactions::{
    Begin, Commit, HasLedger, Ledger, Read as ReadBalance, Rollback, TransferError,
    Write as WriteBalance, move_money,
};

/// Reads a value.
pub struct Read;

/// Changes a value.
pub struct Write;

/// Writes to the log.
pub struct Log;

/// A value is missing, or the archive cannot store it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Missing;

/// Why a report cannot be written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReportError {
    /// The archive has no data for it.
    NoData,
}

impl From<Missing> for ReportError {
    fn from(Missing: Missing) -> Self {
        Self::NoData
    }
}

/// Stores values.
#[service]
pub trait Archive {
    /// Returns a value.
    #[emits(Read)]
    async fn load(&self, id: u64) -> Result<u64, Missing>;

    /// Changes a value.
    #[emits(Write)]
    async fn store(&self, id: u64, value: u64) -> Result<(), Missing>;

    /// Writes to the log.
    #[emits(Log)]
    async fn log(&self, event: &str);
}

/// Loads two values. If the first one is missing, it does not look for the second one.
#[effect]
#[requires(Archive)]
#[effects(on_ok(Read = exactly(2)), on_err(Read = between(1, 2)))]
pub async fn load_pair(id: u64) -> Result<(u64, u64), Missing> {
    let first = env.archive().load(id).await;
    let first = first?;
    let second = env.archive().load(id + 1).await?;
    Ok((first, second))
}

/// Writes to the log only if a value is missing, and returns the result that it has stored.
#[effect]
#[requires(Archive)]
#[effects(
    on_ok(Read = exactly(2), Log = exactly(0)),
    on_err(Read = between(1, 2), Log = exactly(1)),
)]
pub async fn load_and_log(id: u64) -> Result<(u64, u64), Missing> {
    let pair = load_pair(id).await;
    if pair.is_err() {
        env.archive().log("missing").await;
    }
    pair
}

/// Loads two pairs, and looks at them only when it has both.
#[effect]
#[requires(Archive)]
#[effects(on_ok(Read = exactly(4)), on_err(Read = between(2, 4)))]
pub async fn compare(left: u64, right: u64) -> Result<bool, Missing> {
    let left = load_pair(left).await;
    let right = load_pair(right).await;
    Ok(left? == right?)
}

/// Stores a value only if there is none, and returns the one that is there afterwards.
#[effect]
#[requires(Archive)]
#[effects(
    on_ok(Read = exactly(1), Write = at_most(1)),
    on_err(Read = exactly(1), Write = exactly(1)),
)]
pub async fn load_or_store(id: u64, value: u64) -> Result<u64, Missing> {
    let current = env.archive().load(id).await;
    if current.is_err() {
        env.archive().store(id, value).await?;
    }
    Ok(current.unwrap_or(value))
}

/// Sends a second request if the first one fails.
#[effect]
#[requires(Remote)]
#[effects(on_ok(crate::retries::Network = between(1, 2)), on_err(crate::retries::Network = exactly(2)))]
pub async fn send_twice(key: u64) -> Result<String, Unavailable> {
    let first = env.remote().send(key).await;
    if first.is_ok() {
        return first;
    }
    env.remote().send(key).await
}

/// Turns an error into one of its own, and writes to the log in any case.
#[effect]
#[requires(Archive)]
#[effects(
    Log = exactly(1),
    on_ok(Read = exactly(2)),
    on_err(Read = between(1, 2)),
)]
pub async fn report(id: u64) -> Result<u64, ReportError> {
    let pair = load_pair(id).await.map_err(ReportError::from);
    env.archive().log("loaded").await;
    let (first, second) = pair?;
    Ok(first + second)
}

/// Moves money in a transaction, and returns the result that decided how the transaction ends.
#[effect]
#[requires(Ledger)]
#[effects(
    Begin = exactly(1),
    on_ok(ReadBalance = exactly(2), WriteBalance = exactly(2), Commit = exactly(1)),
    on_err(ReadBalance = between(1, 2), WriteBalance = at_most(2), Rollback = exactly(1)),
)]
pub async fn transfer(from: u64, to: u64, amount: u64) -> Result<(), TransferError> {
    env.ledger().begin().await;
    let result = move_money(from, to, amount).await;
    match result {
        Ok(()) => env.ledger().commit().await,
        Err(_) => env.ledger().rollback().await,
    }
    result
}

/// Always writes to the log at the end, and then returns the first result.
#[effect]
#[requires(Archive)]
#[effects(
    Log = exactly(2),
    on_ok(Read = exactly(2)),
    on_err(Read = between(1, 2)),
)]
pub async fn load_and_close(id: u64) -> Result<(u64, u64), Missing> {
    env.archive().log("open").await;
    let pair = load_pair(id).await;
    env.archive().log("close").await;
    pair
}

/// Loads three pairs, and writes each result to the log before it looks at it.
#[effect]
#[requires(Archive)]
#[effects(
    on_ok(Read = exactly(6), Log = exactly(3)),
    on_err(Read = between(1, 6), Log = between(1, 3)),
)]
pub async fn load_batch(ids: [u64; 3]) -> Result<u64, Missing> {
    let mut sum = 0;
    for index in 0..3 {
        let pair = load_pair(ids[index]).await;
        env.archive().log("loaded").await;
        let (first, second) = pair?;
        sum += first + second;
    }
    Ok(sum)
}
