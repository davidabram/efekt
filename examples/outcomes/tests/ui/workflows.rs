//! Keeps results in variables, and states contracts that do not follow from them.

use efekt::effect;
use outcomes::transactions::{Begin, Commit, HasLedger, Ledger, Rollback, TransferError, Write};
use outcomes::workflows::{Archive, HasArchive, Log, Missing, Read, load_pair};

/// The log is written after a success as well.
#[effect]
#[requires(Archive)]
#[effects(on_ok(Read = exactly(2)), on_err(Read = between(1, 2), Log = exactly(1)))]
async fn logs_too_often(id: u64) -> Result<(u64, u64), Missing> {
    let pair = load_pair(id).await;
    env.archive().log("done").await;
    pair
}

/// The variable knows about the first pair, not about the second one.
#[effect]
#[requires(Archive)]
#[effects(on_ok(Read = exactly(4)), on_err(Read = between(2, 4)))]
async fn returns_the_first_result(id: u64) -> Result<(u64, u64), Missing> {
    let first = load_pair(id).await;
    let _second = load_pair(id).await;
    first
}

/// `?` ends the function before the second pair.
#[effect]
#[requires(Archive)]
#[effects(on_ok(Read = exactly(4)), on_err(Read = between(2, 4)))]
async fn looks_too_early(id: u64) -> Result<u64, Missing> {
    let first = load_pair(id).await;
    let (first, _) = first?;
    let second = load_pair(id).await;
    second.map(|(_, second)| first + second)
}

/// The first iteration can be the last one.
#[effect]
#[requires(Archive)]
#[effects(on_ok(Read = exactly(6)), on_err(Read = between(2, 6)))]
async fn stops_in_a_loop() -> Result<(), Missing> {
    for id in 0..3 {
        let pair = load_pair(id).await;
        pair?;
    }
    Ok(())
}

/// The branches are the wrong way around.
#[effect]
#[requires(Ledger)]
#[effects(
    Begin = exactly(1),
    Write = exactly(1),
    on_ok(Commit = exactly(1)),
    on_err(Rollback = exactly(1)),
)]
async fn ends_the_wrong_way() -> Result<(), TransferError> {
    env.ledger().begin().await;
    let result = env.ledger().write(1, 1).await;
    if result.is_err() {
        env.ledger().commit().await;
    } else {
        env.ledger().rollback().await;
    }
    result
}

fn main() {}
