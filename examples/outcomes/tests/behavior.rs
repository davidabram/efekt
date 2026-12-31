//! Compares the contracts with what the functions do for every combination of failures.

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::future::{Pending, pending};
use std::pin::pin;
use std::rc::Rc;
use std::task::{Context, Waker};

use efekt::{Computation, Effect, Environment};
use outcomes::retries::{self, Copies, Remote, Unavailable};
use outcomes::transactions::{self, Ledger, TransferError};
use pollster::block_on;

/// Answers according to a script, and records every operation.
#[derive(Default)]
struct Script {
    /// Which of the operations fail.
    failures: Vec<bool>,
    position: Cell<usize>,
    calls: RefCell<String>,
}

impl Script {
    fn record(&self, call: char) {
        self.calls.borrow_mut().push(call);
    }

    fn fails(&self) -> bool {
        let position = self.position.replace(self.position.get() + 1);
        self.failures.get(position).copied().unwrap_or(false)
    }
}

impl Remote for Script {
    async fn send(&self, key: u64) -> Result<String, Unavailable> {
        self.record('n');
        if self.fails() {
            Err(Unavailable)
        } else {
            Ok(key.to_string())
        }
    }
}

impl Copies for Script {
    async fn find(&self, key: u64) -> Option<String> {
        self.record('c');
        (!self.fails()).then(|| key.to_string())
    }
}

impl Ledger for Script {
    async fn begin(&self) {
        self.record('b');
    }

    async fn balance(&self, _: u64) -> Result<u64, TransferError> {
        self.record('r');
        if self.fails() {
            Err(TransferError::Rejected)
        } else {
            Ok(10)
        }
    }

    async fn write(&self, _: u64, _: u64) -> Result<(), TransferError> {
        self.record('w');
        if self.fails() {
            Err(TransferError::Rejected)
        } else {
            Ok(())
        }
    }

    async fn commit(&self) {
        self.record('+');
    }

    async fn rollback(&self) {
        self.record('-');
    }
}

#[derive(Environment)]
struct App {
    #[provides(Remote, Copies, Ledger)]
    script: Script,
}

/// Returns the operations of every execution that succeeds, and of every one that fails.
fn observe<C>(program: impl Fn() -> Effect<C>, operations: u32) -> [BTreeSet<String>; 2]
where
    C: Computation<Rc<App>>,
{
    let mut observed = [BTreeSet::new(), BTreeSet::new()];
    for failures in 0..1_u32 << operations {
        let failures = (0..operations).map(|index| failures >> index & 1 == 1);
        let script = Script {
            failures: failures.collect(),
            ..Script::default()
        };
        let app = Rc::new(App { script });
        let failed = block_on(program().run_with(Rc::clone(&app))).is_err();
        observed[usize::from(failed)].insert(app.script.calls.take());
    }
    observed
}

fn sets<const M: usize, const N: usize>(
    success: [&str; M],
    failure: [&str; N],
) -> [BTreeSet<String>; 2] {
    [
        success.map(str::to_owned).into(),
        failure.map(str::to_owned).into(),
    ]
}

#[test]
fn retries_give_up_after_the_last_attempt() {
    let expected = sets(["n", "nn", "nnn"], ["nnn"]);
    assert_eq!(observe(|| retries::request_with_retries(1), 3), expected);
    let expected = sets(["n", "nn"], ["nn"]);
    assert_eq!(observe(|| retries::request_twice(1), 2), expected);
    let expected = sets(["n", "nn", "nnn", "nnnc"], ["nnnc"]);
    assert_eq!(observe(|| retries::request_or_copy(1), 4), expected);

    let [success, failure] = observe(|| retries::request_all(1), 12);
    let lengths = |calls: &BTreeSet<String>| {
        let lengths: BTreeSet<_> = calls.iter().map(String::len).collect();
        (*lengths.first().unwrap(), *lengths.last().unwrap())
    };
    assert_eq!(lengths(&success), (10, 18));
    assert_eq!(lengths(&failure), (3, 12));
}

#[test]
fn transactions_end_once() {
    let expected = sets(["bw+"], ["bw-"]);
    assert_eq!(observe(|| transactions::set_balance(1, 5), 1), expected);
    let expected = sets(["brrww+"], ["br-", "brr-", "brrw-", "brrww-"]);
    assert_eq!(observe(|| transactions::transfer(1, 2, 5), 4), expected);
    let expected = sets([], ["br-"]);
    assert_eq!(observe(|| transactions::transfer(1, 2, 50), 4), expected);
}

/// Never answers a write.
struct Stuck(RefCell<String>);

impl Ledger for Stuck {
    async fn begin(&self) {
        self.0.borrow_mut().push('b');
    }

    async fn balance(&self, _: u64) -> Result<u64, TransferError> {
        Ok(10)
    }

    async fn write(&self, _: u64, _: u64) -> Result<(), TransferError> {
        self.0.borrow_mut().push('w');
        let forever: Pending<()> = pending();
        forever.await;
        Ok(())
    }

    async fn commit(&self) {
        self.0.borrow_mut().push('+');
    }

    async fn rollback(&self) {
        self.0.borrow_mut().push('-');
    }
}

/// A contract is about effects that end. A future that is dropped has only its greatest numbers.
#[test]
fn a_dropped_transaction_has_no_end() {
    #[derive(Environment)]
    struct App {
        #[provides(Ledger)]
        ledger: Stuck,
    }

    let app = App {
        ledger: Stuck(RefCell::default()),
    };
    {
        let mut future = pin!(transactions::set_balance(1, 5).run_with(&app));
        let mut context = Context::from_waker(Waker::noop());
        assert!(future.as_mut().poll(&mut context).is_pending());
        assert!(future.as_mut().poll(&mut context).is_pending());
    }
    assert_eq!(*app.ledger.0.borrow(), "bw");
}
