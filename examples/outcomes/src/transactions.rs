//! Transactions that end with exactly one commit or exactly one rollback.
//!
//! The contracts state how often the operations are attempted. They do not state in which order that
//! happens, that both ends belong to the same transaction, or that the database does what it says. If
//! a future is dropped, its transaction has neither a commit nor a rollback.

use efekt::{effect, service};

/// Begins a transaction.
pub struct Begin;

/// Reads in a transaction.
pub struct Read;

/// Writes in a transaction.
pub struct Write;

/// Makes the writes of a transaction visible.
pub struct Commit;

/// Discards the writes of a transaction.
pub struct Rollback;

/// Why money cannot be moved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TransferError {
    /// The account does not have enough money.
    Insufficient,
    /// The database rejects an operation.
    Rejected,
}

/// Stores the balances of accounts.
#[service]
pub trait Ledger {
    /// Begins a transaction.
    #[emits(Begin)]
    async fn begin(&self);

    /// Returns the balance of an account.
    #[emits(Read)]
    async fn balance(&self, account: u64) -> Result<u64, TransferError>;

    /// Changes the balance of an account.
    #[emits(Write)]
    async fn write(&self, account: u64, balance: u64) -> Result<(), TransferError>;

    /// Ends the transaction and keeps its writes.
    #[emits(Commit)]
    async fn commit(&self);

    /// Ends the transaction and discards its writes.
    #[emits(Rollback)]
    async fn rollback(&self);
}

/// Writes a balance in a transaction of its own.
#[effect]
#[requires(Ledger)]
#[effects(
    on_ok(
        Begin = exactly(1),
        Write = exactly(1),
        Commit = exactly(1),
        Rollback = exactly(0),
    ),
    on_err(
        Begin = exactly(1),
        Write = exactly(1),
        Commit = exactly(0),
        Rollback = exactly(1),
    ),
)]
pub async fn set_balance(account: u64, balance: u64) -> Result<(), TransferError> {
    env.ledger().begin().await;
    match env.ledger().write(account, balance).await {
        Ok(()) => {
            env.ledger().commit().await;
            Ok(())
        }
        Err(error) => {
            env.ledger().rollback().await;
            Err(error)
        }
    }
}

/// Moves money between two accounts, without a transaction.
#[effect]
#[requires(Ledger)]
#[effects(
    on_ok(Read = exactly(2), Write = exactly(2)),
    on_err(Read = between(1, 2), Write = at_most(2)),
)]
pub async fn move_money(from: u64, to: u64, amount: u64) -> Result<(), TransferError> {
    let ledger = env.ledger();
    let source = ledger.balance(from).await?;
    let Some(rest) = source.checked_sub(amount) else {
        return Err(TransferError::Insufficient);
    };
    let target = ledger.balance(to).await?;
    ledger.write(from, rest).await?;
    ledger.write(to, target + amount).await?;
    Ok(())
}

/// Moves money between two accounts, in a transaction.
///
/// Labels outside of `on_ok` and `on_err` have the same bound for both.
#[effect]
#[requires(Ledger)]
#[effects(
    Begin = exactly(1),
    on_ok(Read = exactly(2), Write = exactly(2), Commit = exactly(1)),
    on_err(Read = between(1, 2), Write = at_most(2), Rollback = exactly(1)),
)]
pub async fn transfer(from: u64, to: u64, amount: u64) -> Result<(), TransferError> {
    env.ledger().begin().await;
    match move_money(from, to, amount).await {
        Ok(()) => {
            env.ledger().commit().await;
            Ok(())
        }
        Err(error) => {
            env.ledger().rollback().await;
            Err(error)
        }
    }
}
