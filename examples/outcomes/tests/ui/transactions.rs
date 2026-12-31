//! Ends transactions in ways that the contract does not allow.

use efekt::effect;
use outcomes::transactions::{
    Begin, Commit, HasLedger, Ledger, Rollback, TransferError as Error, Write,
};

macro_rules! transaction {
    ($name:ident($ledger:ident) $body:block) => {
        #[effect]
        #[requires(Ledger)]
        #[effects(
            Begin = exactly(1),
            Write = exactly(1),
            on_ok(Commit = exactly(1), Rollback = exactly(0)),
            on_err(Commit = exactly(0), Rollback = exactly(1)),
        )]
        async fn $name() -> Result<(), Error> {
            let $ledger = env.ledger();
            $ledger.begin().await;
            $body
        }
    };
}

transaction!(correct(ledger) {
    match ledger.write(1, 1).await {
        Ok(()) => { ledger.commit().await; Ok(()) }
        Err(error) => { ledger.rollback().await; Err(error) }
    }
});

transaction!(missing_rollback(ledger) {
    ledger.write(1, 1).await?;
    ledger.commit().await;
    Ok(())
});

transaction!(double_rollback(ledger) {
    match ledger.write(1, 1).await {
        Ok(()) => { ledger.commit().await; Ok(()) }
        Err(error) => { ledger.rollback().await; ledger.rollback().await; Err(error) }
    }
});

transaction!(double_commit(ledger) {
    match ledger.write(1, 1).await {
        Ok(()) => { ledger.commit().await; ledger.commit().await; Ok(()) }
        Err(error) => { ledger.rollback().await; Err(error) }
    }
});

transaction!(commit_on_error(ledger) {
    match ledger.write(1, 1).await {
        Ok(()) => { ledger.commit().await; Ok(()) }
        Err(error) => { ledger.commit().await; Err(error) }
    }
});

transaction!(rollback_on_success(ledger) {
    match ledger.write(1, 1).await {
        Ok(()) => { ledger.rollback().await; Ok(()) }
        Err(error) => { ledger.rollback().await; Err(error) }
    }
});

transaction!(second_write(ledger) {
    ledger.write(2, 2).await.ok();
    match ledger.write(1, 1).await {
        Ok(()) => { ledger.commit().await; Ok(()) }
        Err(error) => { ledger.rollback().await; Err(error) }
    }
});

transaction!(no_write(ledger) {
    ledger.commit().await;
    Ok(())
});

fn main() {}
