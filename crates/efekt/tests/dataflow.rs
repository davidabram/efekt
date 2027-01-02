//! Contracts for functions that store what they find out about a length, match on it, or visit a part of a slice.
//!
//! The compiler checks each contract for all lengths. The tests compare which elements a function reads with what
//! the same program does without effects, for lengths around every literal in it.

use std::cell::{Cell, RefCell};

use efekt::{Environment, effect, service};
use pollster::block_on;

struct Read;

#[service]
trait Store {
    #[emits(Read)]
    async fn read(&self, id: &u64) -> Result<u64, String>;
}

/// Remembers which elements are read, and fails at one of them.
#[derive(Default)]
struct Log {
    ids: RefCell<Vec<u64>>,
    failure: Cell<Option<u64>>,
}

impl Store for Log {
    async fn read(&self, id: &u64) -> Result<u64, String> {
        self.ids.borrow_mut().push(*id);
        if self.failure.get() == Some(*id) {
            Err(format!("{id} is missing"))
        } else {
            Ok(*id)
        }
    }
}

#[derive(Environment)]
struct App {
    #[provides(Store)]
    log: Log,
}

const LENGTHS: [u64; 11] = [0, 1, 2, 3, 4, 5, 9, 10, 11, 30, 31];

/// Runs a function for slices of several lengths, without and with a failure at each element.
///
/// `expected` are the elements that it reads if none of them fails. The function ends after one that does if it is
/// `fallible`.
macro_rules! check {
    ($function:ident, $ids:ident => $expected:expr) => {
        check!($function, false, $ids => $expected);
    };
    (fallible $function:ident, $ids:ident => $expected:expr) => {
        check!($function, true, $ids => $expected);
    };
    ($function:ident, $is_fallible:literal, $ids:ident => $expected:expr) => {
        for length in LENGTHS {
            let all: Vec<u64> = (0..length).collect();
            let $ids = &all[..];
            let expected: Vec<u64> = $expected;
            for failure in [None].into_iter().chain((0..length).map(Some)) {
                let app = App { log: Log::default() };
                app.log.failure.set(failure);
                let result = block_on($function($ids).run_with(&app));
                let failed = expected.iter().position(|id| Some(*id) == failure);
                let count = match failed.filter(|_| $is_fallible) {
                    Some(position) => position + 1,
                    None => expected.len(),
                };
                assert_eq!(app.log.ids.into_inner(), expected[..count], "{length}, {failure:?}");
                assert_eq!(result.is_err(), $is_fallible && failed.is_some(), "{length}, {failure:?}");
            }
        }
    };
}

#[effect]
#[requires(Store)]
#[effects(on_ok(Read = exactly(ids.len())), on_err(Read = at_most(ids.len())))]
async fn read_all(ids: &[u64]) -> Result<(), String> {
    for id in ids {
        env.store().read(id).await?;
    }
    Ok(())
}

#[test]
fn a_variable_can_be_a_length() {
    #[effect]
    #[requires(Store)]
    #[effects(Read = at_most(ids.len()))]
    async fn guarded(ids: &[u64]) -> Result<(), String> {
        let count = ids.len();
        let has_ids = count > 0;
        if has_ids {
            env.store().read(&ids[0]).await?;
        }
        Ok(())
    }

    #[effect]
    #[requires(Store)]
    #[effects(on_ok(Read = exactly(ids.len())), on_err(Read = at_most(ids.len())))]
    async fn by_index(ids: &[u64]) -> Result<(), String> {
        let length: usize = ids.len();
        let count = length;
        if count == 0 {
            return Ok(());
        }
        env.store().read(&ids[0]).await?;
        let rest = &ids[1..];
        let remaining = rest.len();
        for index in 0..remaining {
            env.store().read(&rest[index]).await?;
        }
        Ok(())
    }

    check!(fallible guarded, ids => ids.iter().take(1).copied().collect());
    check!(fallible by_index, ids => ids.to_vec());
}

#[test]
fn a_variable_can_be_a_condition() {
    #[effect]
    #[requires(Store)]
    #[effects(Read = at_most(ids.len()))]
    async fn negated(ids: &[u64]) -> Result<(), String> {
        let few = ids.len() < 3;
        let many = !few;
        let chosen = many;
        if (chosen) && !few {
            for _ in 0..3 {
                env.store().read(&ids[2]).await?;
            }
        }
        Ok(())
    }

    #[effect]
    #[requires(Store)]
    #[effects(Read = at_most(ids.len()))]
    async fn combined(ids: &[u64]) -> Result<(), String> {
        let count = ids.len();
        let some = !ids.is_empty() && count <= 4;
        let other = count == 0 || some;
        for id in ids.iter().take(2) {
            if other {
                env.store().read(id).await?;
            }
        }
        Ok(())
    }

    check!(fallible negated, ids => if ids.len() < 3 { vec![] } else { vec![2; 3] });
    check!(fallible combined, ids => if ids.len() > 4 { vec![] } else { ids.iter().take(2).copied().collect() });
}

/// The operand of `&&` runs once at most, however often the variable is used.
#[test]
fn a_stored_condition_is_evaluated_once() {
    #[effect]
    #[requires(Store)]
    #[effects(Read = at_most(ids.len()))]
    async fn once(ids: &[u64]) -> Result<(), String> {
        let is_found = !ids.is_empty() && env.store().read(&ids[0]).await.is_ok();
        let is_missing = !is_found;
        if is_found && !is_missing {
            return Ok(());
        }
        if is_found || is_missing {
            return Ok(());
        }
        Ok(())
    }

    #[effect]
    #[requires(Store)]
    #[effects(Read = exactly(ids.len()))]
    async fn skipped(ids: &[u64]) -> Result<(), String> {
        let is_done = ids.is_empty() || env.store().read(&ids[0]).await.is_ok();
        let count = ids.len();
        if count > 1 {
            for id in &ids[1..] {
                let _ = env.store().read(id).await;
            }
        }
        let _ = is_done;
        Ok(())
    }

    check!(once, ids => ids.iter().take(1).copied().collect());
    check!(skipped, ids => ids.to_vec());
}

#[test]
fn another_variable_with_the_same_name_is_another_one() {
    #[effect]
    #[requires(Store)]
    #[effects(Read = exactly(ids.len()))]
    async fn shadowed(ids: &[u64]) -> Result<(), String> {
        let n = ids.len();
        let r#match = n == 0;
        {
            let n = 3;
            let r#match = n == 4;
            let _ = (n, r#match);
        }
        if r#match {
            return Ok(());
        }
        for n in 0..r#n {
            let _ = env.store().read(&ids[n]).await;
        }
        Ok(())
    }

    check!(shadowed, ids => ids.to_vec());
}

#[test]
fn a_match_tells_lengths_apart() {
    #[effect]
    #[requires(Store)]
    #[effects(Read = at_most(ids.len()))]
    async fn ranges(ids: &[u64]) -> Result<(), String> {
        let count = ids.len();
        match count {
            0 | 1 => {}
            2..5 => {
                env.store().read(&ids[0]).await?;
                env.store().read(&ids[1]).await?;
            }
            5..=9 => {
                for id in 0..5 {
                    env.store().read(&id).await?;
                }
            }
            10.. => return read_all(ids).await,
        }
        Ok(())
    }

    #[effect]
    #[requires(Store)]
    #[effects(Read = exactly(ids.len()))]
    async fn named(ids: &[u64]) -> Result<(), String> {
        match ids.len() {
            0 => {}
            count if ids[0] == 1 => {
                for index in 0..count {
                    let _ = env.store().read(&ids[index]).await;
                }
            }
            1 => {
                let _ = env.store().read(&ids[0]).await;
            }
            count => {
                for index in 0..count {
                    let _ = env.store().read(&ids[index]).await;
                }
            }
        }
        Ok(())
    }

    check!(fallible ranges, ids => match ids.len() {
        0 | 1 => vec![],
        2..5 => vec![0, 1],
        5..=9 => vec![0, 1, 2, 3, 4],
        _ => ids.to_vec(),
    });
    check!(named, ids => ids.to_vec());
}

#[test]
fn a_pattern_takes_a_slice_apart() {
    #[effect]
    #[requires(Store)]
    #[effects(Read = exactly(ids.len()))]
    async fn arms(ids: &[u64]) -> Result<(), String> {
        match ids {
            [] => {}
            [head, tail @ ..] => {
                let _ = env.store().read(head).await;
                for id in tail {
                    let _ = env.store().read(id).await;
                }
            }
        }
        Ok(())
    }

    #[effect]
    #[requires(Store)]
    #[effects(on_ok(Read = exactly(ids.len())), on_err(Read = at_most(ids.len())))]
    async fn ends(ids: &[u64]) -> Result<(), String> {
        if let [first, middle @ .., last] = ids {
            env.store().read(first).await?;
            read_all(middle).await?;
            env.store().read(last).await?;
        } else if let [only] = ids {
            env.store().read(only).await?;
        }
        Ok(())
    }

    #[effect]
    #[requires(Store)]
    #[effects(on_ok(Read = exactly(ids.len())), on_err(Read = at_most(ids.len())))]
    async fn early(ids: &[u64]) -> Result<(), String> {
        let empty = ids.is_empty();
        if empty {
            return Ok(());
        }
        let [init @ .., last] = ids else {
            return Ok(());
        };
        read_all(init).await?;
        env.store().read(last).await?;
        Ok(())
    }

    check!(arms, ids => ids.to_vec());
    check!(fallible ends, ids => ids.to_vec());
    check!(fallible early, ids => ids.to_vec());
}

/// An element that does not match says nothing about the length.
#[test]
fn an_element_can_decide_as_well() {
    #[effect]
    #[requires(Store)]
    #[effects(Read = exactly(ids.len()))]
    async fn elements(ids: &[u64]) -> Result<(), String> {
        match ids {
            [1, ..] | [_] => {
                for id in ids {
                    let _ = env.store().read(id).await;
                }
            }
            [0, second, rest @ ..] if *second == 1 => {
                let _ = env.store().read(&0).await;
                let _ = env.store().read(second).await;
                let _ = read_each(rest).await;
            }
            [] => {}
            all => {
                let _ = read_each(all).await;
            }
        }
        Ok(())
    }

    check!(elements, ids => ids.to_vec());
}

#[effect]
#[requires(Store)]
#[effects(Read = exactly(ids.len()))]
async fn read_each(ids: &[u64]) -> Result<(), String> {
    for (_, id) in ids.iter().enumerate() {
        let _ = env.store().read(id).await;
    }
    Ok(())
}

#[test]
fn an_adapter_limits_the_number_of_iterations() {
    #[effect]
    #[requires(Store)]
    #[effects(Read = at_most(10))]
    async fn page(ids: &[u64]) -> Result<(), String> {
        for id in ids.iter().take(10) {
            env.store().read(id).await?;
        }
        Ok(())
    }

    #[effect]
    #[requires(Store)]
    #[effects(Read = at_most(20))]
    async fn second_page(ids: &[u64]) -> Result<(), String> {
        for id in ids.iter().skip(10).take(20) {
            env.store().read(id).await?;
        }
        Ok(())
    }

    #[effect]
    #[requires(Store)]
    #[effects(Read = at_most(3))]
    async fn even(ids: &[u64]) -> Result<(), String> {
        for id in ids.iter().filter(|id| *id % 2 == 0).take(4).skip(1) {
            env.store().read(id).await?;
        }
        Ok(())
    }

    check!(fallible page, ids => ids.iter().take(10).copied().collect());
    check!(fallible second_page, ids => ids.iter().skip(10).take(20).copied().collect());
    check!(fallible even, ids => ids.iter().filter(|id| *id % 2 == 0).take(4).skip(1).copied().collect());
}

#[test]
fn several_loops_visit_each_element_once() {
    #[effect]
    #[requires(Store)]
    #[effects(Read = exactly(ids.len()))]
    async fn halves(ids: &[u64]) -> Result<(), String> {
        for id in ids.iter().take(5) {
            let _ = env.store().read(id).await;
        }
        for id in ids.iter().skip(5) {
            let _ = env.store().read(id).await;
        }
        Ok(())
    }

    #[effect]
    #[requires(Store)]
    #[effects(Read = exactly(ids.len()))]
    async fn pages(ids: &[u64]) -> Result<(), String> {
        for id in ids.iter().take(3) {
            let _ = env.store().read(id).await;
        }
        for id in ids.iter().take(10).skip(3) {
            let _ = env.store().read(id).await;
        }
        for id in ids.iter().skip(10).take(20) {
            let _ = env.store().read(id).await;
        }
        for (_, id) in ids.iter().enumerate().skip(30) {
            let _ = env.store().read(id).await;
        }
        Ok(())
    }

    #[effect]
    #[requires(Store)]
    #[effects(Read = exactly(ids.len()))]
    async fn reversed(ids: &[u64]) -> Result<(), String> {
        for id in ids.iter().rev() {
            let _ = env.store().read(id).await;
        }
        for _ in (0..4).rev().take(0) {
            let _ = env.store().read(&0).await;
        }
        Ok(())
    }

    check!(halves, ids => ids.to_vec());
    check!(pages, ids => ids.to_vec());
    check!(reversed, ids => ids.iter().rev().copied().collect());
}

#[cfg(feature = "alloc")]
#[test]
fn a_vector_is_a_slice_as_well() {
    #[effect]
    #[requires(Store)]
    #[effects(Read = exactly(ids.len()))]
    async fn vector(ids: &Vec<u64>) -> Result<(), String> {
        let count = ids.len();
        let some = count > 0;
        if some && let [first, rest @ ..] = ids.as_slice() {
            let _ = env.store().read(first).await;
            for id in rest.iter().take(2) {
                let _ = env.store().read(id).await;
            }
            for id in rest.iter().skip(2) {
                let _ = env.store().read(id).await;
            }
        }
        Ok(())
    }

    for length in LENGTHS {
        let ids: Vec<u64> = (0..length).collect();
        let app = App {
            log: Log::default(),
        };
        block_on(vector(&ids).run_with(&app)).unwrap();
        assert_eq!(app.log.ids.into_inner(), ids);
    }
}

/// A graded function evaluates each macro on its own, so the contract still refers to the variables before it.
#[test]
fn a_macro_does_not_replace_a_variable() {
    macro_rules! declare {
        ($name:ident = $value:expr) => {
            let $name = $value;
        };
    }

    #[effect]
    #[requires(Store)]
    #[effects(Read = exactly(ids.len()))]
    #[allow(unused_variables)]
    async fn declared(ids: &[u64]) -> Result<(), String> {
        let count = ids.len();
        declare!(ids = [0; 99]);
        declare!(count = 99);
        for index in 0..count {
            let _ = env.store().read(&ids[index]).await;
        }
        Ok(())
    }

    check!(declared, ids => ids.to_vec());
}
