//! A contract does not change what a function does, whatever the macros in it expand to.
//!
//! Each function exists twice, without and with a contract. Both have to do the same in the same order: read the
//! same elements, drop the same values at the same time, and return the same result. The contract needs no memory.

use std::cell::RefCell;

use efekt::{Environment, effect, service};
use pollster::block_on;

struct Read;

#[service]
trait Store {
    #[emits(Read)]
    async fn read(&self, id: &u64) -> Result<u64, String>;
}

thread_local! {
    static TRACE: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

fn trace(event: String) {
    TRACE.with_borrow_mut(|trace| trace.push(event));
}

/// Fails at one of the elements.
struct Traced {
    failure: u64,
}

impl Store for Traced {
    async fn read(&self, id: &u64) -> Result<u64, String> {
        trace(format!("read {id}"));
        if *id == self.failure {
            Err(format!("{id} is missing"))
        } else {
            Ok(*id)
        }
    }
}

#[derive(Environment)]
struct App {
    #[provides(Store)]
    store: Traced,
}

/// Tells when it is dropped.
struct Guard(&'static str);

impl Guard {
    fn is_short(&self) -> bool {
        self.0.len() == 1
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        trace(format!("drop {}", self.0));
    }
}

#[derive(Clone, Copy, Debug)]
struct Position {
    line: u64,
    column: u64,
}

impl Position {
    fn advance(&mut self) {
        self.column += 1;
    }
}

macro_rules! declare {
    ($name:ident = $value:expr) => {
        let $name = $value;
    };
}

macro_rules! declare_item {
    ($name:ident = $value:expr) => {
        const $name: usize = $value;
    };
}

/// Declares a variable that only the macro can use.
macro_rules! note {
    ($($text:tt)*) => {
        let count = format!($($text)*);
        trace(count);
    };
}

macro_rules! same {
    ($value:expr) => {
        $value
    };
}

macro_rules! field {
    ($value:ident.$field:ident) => {
        $value.$field
    };
}

macro_rules! some_if {
    ($condition:expr, $value:ident) => {
        if $condition { Some($value) } else { None }
    };
}

/// Runs a function for slices of several lengths, without and with a failure, and compares it with the same
/// function without the contract.
macro_rules! compare {
    ($environment:literal, $ids:ident; $($name:ident $contract:tt $body:block)*) => {$({
        #[effect(env = $environment)]
        #[requires(Store)]
        #[allow(non_upper_case_globals, unused, clippy::all, clippy::pedantic, reason = "unusual on purpose")]
        async fn expected($ids: &[u64]) -> Result<String, String> $body

        #[effect(env = $environment)]
        #[requires(Store)]
        #[effects $contract]
        #[allow(non_upper_case_globals, unused, clippy::all, clippy::pedantic, reason = "unusual on purpose")]
        async fn $name($ids: &[u64]) -> Result<String, String> $body

        for length in [0, 1, 2, 5] {
            for failure in [0, 1, u64::MAX] {
                let ids: Vec<u64> = (0..length).collect();
                let app = App { store: Traced { failure } };
                let result = block_on(expected(&ids).run_with(&app));
                let expected_trace = TRACE.take();
                assert_eq!(block_on($name(&ids).run_with(&app)), result, stringify!($name));
                assert_eq!(TRACE.take(), expected_trace, stringify!($name));
                let size = size_of_val(&$name(&ids).run_with(&app));
                assert!(size <= size_of_val(&expected(&ids).run_with(&app)), stringify!($name));
            }
        }
    })*};
}

#[test]
fn a_macro_can_replace_a_variable() {
    macro_rules! replace_count {
        ($name:ident) => {
            let $name = 99usize;
        };
    }

    #[effect]
    #[effects()]
    #[allow(unused_variables)]
    async fn replaced() -> Result<usize, String> {
        let count = 3usize;
        replace_count!(count);
        Ok(count)
    }

    assert_eq!(block_on(replaced().run()), Ok(99));
}

#[test]
fn a_statement_declares_the_same_variables() {
    compare! { "env", ids;
        local (Read = exactly(0)) { let count = 3; declare!(count = 99); Ok(count.to_string()) }
        parameter (Read = exactly(3)) {
            declare!(ids = [7, 8, 9]);
            for id in 0..3 { let _ = env.store().read(&ids[id]).await; }
            Ok(ids.len().to_string())
        }
        length (Read = exactly(ids.len())) {
            let count = ids.len();
            for id in ids { let _ = env.store().read(id).await; }
            declare!(count = "replaced");
            Ok(count.to_string())
        }
        another_one (Read = exactly(ids.len())) {
            let count = ids.len();
            declare!(other = 99);
            note!("{count}");
            for index in 0..count { let _ = env.store().read(&ids[index]).await; }
            Ok((count + other).to_string())
        }
        within_a_block (Read = at_most(ids.len())) {
            let count = ids.len();
            { declare!(count = 99); }
            for index in 0..count {
                declare!(index = &ids[index]);
                env.store().read(index).await?;
            }
            Ok(count.to_string())
        }
        item (Read = exactly(0)) {
            let count = 3;
            { let before = count; declare_item!(count = 99); Ok(before.to_string()) }
        }
        result (Read = exactly(1)) {
            let result = env.store().read(&1).await;
            declare!(result = Ok::<u64, String>(7));
            result.map(|id| id.to_string())
        }
    }
}

#[test]
fn an_expression_has_the_same_effects() {
    compare! { "env", ids;
        assigned (Read = exactly(0)) {
            let mut position = Position { line: 1, column: 1 };
            field!(position.line) = 2;
            field!(position.line) += 3;
            same!(position).column = 4;
            Ok(format!("{position:?}"))
        }
        borrowed (Read = exactly(0)) {
            let mut position = Position { line: 1, column: 1 };
            *(&mut field!(position.line)) = 2;
            same!(position).advance();
            Ok(format!("{position:?}"))
        }
        moved_sometimes (Read = exactly(1)) {
            let guard = Guard("a");
            let moved = some_if!(ids.len() > 1, guard);
            let _ = env.store().read(&1).await;
            Ok(moved.is_some().to_string())
        }
        not_moved (Read = exactly(1)) {
            let guard = Guard("a");
            let _ = same!(guard);
            let _ = env.store().read(&1).await;
            Ok(String::new())
        }
        temporary (Read = exactly(1)) {
            let both = (same!(Guard("a").is_short()), trace("after".to_owned()));
            env.store().read(&1).await.map(|id| id.to_string())
        }
        returned (Read = at_most(ids.len())) {
            let guard = Guard("a");
            for id in ids {
                if let Err(error) = env.store().read(id).await { return Err(same!(error)); }
            }
            same!(Ok(format!("{}", ids.len())))
        }
    }
}

#[test]
fn standard_macros_keep_what_is_known() {
    compare! { "env", ids;
        statements (Read = exactly(ids.len())) {
            let count = ids.len();
            assert!(count < 100);
            assert_eq!(count, ids.len(), "{count}");
            debug_assert!(!ids.contains(&99));
            for index in 0..count { let _ = env.store().read(&ids[index]).await; }
            Ok(String::new())
        }
        values (Read = at_most(ids.len())) {
            let (text, list) = (format!("{}", ids.len()), vec![ids.len(), 1]);
            for id in ids { env.store().read(id).await?; }
            Ok(text + &list.len().to_string())
        }
        outcomes (on_ok(Read = exactly(2)), on_err(Read = exactly(1))) {
            let first = env.store().read(&0).await;
            assert!(first.is_ok() || first.is_err());
            match first {
                Ok(id) => { let _ = env.store().read(&(id + 1)).await; Ok(format!("{id}")) }
                Err(error) => { note!("{error}"); Err(error) }
            }
        }
    }
}
