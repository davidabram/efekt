//! A service whose operations fail and decide in every possible combination.

use std::cell::{Cell, RefCell};
use std::future::ready;
use std::ops::RangeInclusive;

use efekt::{Environment, service};

pub struct Read;
pub struct Write;

#[service]
pub trait Store {
    #[emits(Read)]
    async fn read(&self) -> Result<u32, ()>;

    #[emits(Write)]
    fn write(&self, value: u32) -> impl Future<Output = Result<(), ()>>;

    #[emits(Read = 2, Write)]
    async fn swap(&self) -> Result<(), ()>;

    #[emits()]
    fn decide(&self) -> bool;

    #[emits()]
    async fn flush(&self) {}
}

/// Follows a script of decisions, and counts the operations that it performs.
#[derive(Default)]
pub struct Script {
    pub decisions: RefCell<Vec<bool>>,
    pub position: Cell<usize>,
    pub reads: Cell<usize>,
    pub writes: Cell<usize>,
}

impl Script {
    pub fn next(&self) -> bool {
        let position = self.position.replace(self.position.get() + 1);
        let mut decisions = self.decisions.borrow_mut();
        if position == decisions.len() {
            decisions.push(false);
        }
        decisions[position]
    }

    /// Chooses the next combination of decisions, unless this was the last one.
    pub fn advance(&self) -> bool {
        self.position.take();
        self.reads.take();
        self.writes.take();
        let mut decisions = self.decisions.borrow_mut();
        while decisions.pop_if(|decision| *decision).is_some() {}
        decisions.last_mut().map(|last| *last = true).is_some()
    }
}

impl Store for Script {
    async fn read(&self) -> Result<u32, ()> {
        self.reads.update(|count| count + 1);
        ready(()).await;
        if self.next() { Err(()) } else { Ok(1) }
    }

    async fn write(&self, _: u32) -> Result<(), ()> {
        self.writes.update(|count| count + 1);
        if self.next() { Err(()) } else { Ok(()) }
    }

    async fn swap(&self) -> Result<(), ()> {
        self.reads.update(|count| count + 2);
        self.writes.update(|count| count + 1);
        if self.next() { Err(()) } else { Ok(()) }
    }

    fn decide(&self) -> bool {
        self.next()
    }
}

#[derive(Default, Environment)]
pub struct App {
    #[provides(Store)]
    pub store: Script,
}

/// Runs a program with every script, and returns how many reads and writes occurred.
macro_rules! observe {
    ($program:expr) => {{
        let app = $crate::script::App::default();
        let mut reads = Vec::new();
        let mut writes = Vec::new();
        loop {
            let _ = pollster::block_on($program.run_with(&app));
            reads.push(app.store.reads.get());
            writes.push(app.store.writes.get());
            assert!(reads.len() < 10_000, "too many scripts");
            if !app.store.advance() {
                break (
                    $crate::script::range(&reads),
                    $crate::script::range(&writes),
                );
            }
        }
    }};
}

pub fn range(counts: &[usize]) -> RangeInclusive<usize> {
    *counts.iter().min().unwrap()..=*counts.iter().max().unwrap()
}
pub(crate) use observe;
