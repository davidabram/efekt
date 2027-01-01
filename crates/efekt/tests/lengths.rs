//! Contracts for functions that find out something about the length of a slice.
//!
//! The compiler checks each contract for all lengths. The tests count what the functions do for the first few of
//! them, with and without errors, because the cases that a condition tells apart are always small numbers.

use std::cell::{Cell, RefCell};
use std::panic::{AssertUnwindSafe, catch_unwind};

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

/// Runs a function for the numbers up to 4, without and with a failure at each element. Checks which elements it
/// reads, where `expected` takes the slice and the element that fails.
macro_rules! check {
    ($function:expr, $expected:expr) => {
        for length in 0..5_u64 {
            let ids: Vec<u64> = (0..length).collect();
            for failure in [None].into_iter().chain(ids.iter().copied().map(Some)) {
                let (reads, is_ok) = observe!($function(&ids), failure);
                let expected: (Vec<u64>, bool) = $expected(&*ids, failure);
                assert_eq!((reads, is_ok), expected, "{ids:?} with {failure:?}");
            }
        }
    };
}

macro_rules! observe {
    ($call:expr, $failure:expr) => {{
        let app = App {
            log: Log::default(),
        };
        app.log.failure.set($failure);
        let is_ok = block_on($call.run_with(&app)).is_ok();
        (app.log.ids.into_inner(), is_ok)
    }};
}

/// The elements up to the one that fails, and whether none of them does.
fn until(ids: &[u64], failure: Option<u64>) -> (Vec<u64>, bool) {
    let failure = ids.iter().position(|id| Some(*id) == failure);
    let count = failure.map_or(ids.len(), |position| position + 1);
    (ids[..count].to_vec(), failure.is_none())
}

fn first(ids: &[u64], failure: Option<u64>) -> (Vec<u64>, bool) {
    until(&ids[..ids.len().min(1)], failure)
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
fn a_condition_shows_that_there_is_an_element() {
    #[effect]
    #[requires(Store)]
    #[effects(Read = at_most(ids.len()))]
    async fn guarded(ids: &[u64]) -> Result<(), String> {
        if !ids.is_empty() {
            env.store().read(&ids[0]).await?;
        }
        Ok(())
    }

    #[effect]
    #[requires(Store)]
    #[effects(Read = at_most(ids.len()))]
    #[expect(clippy::len_zero, reason = "the contract depends on this comparison")]
    async fn early(ids: &[u64]) -> Result<(), String> {
        if 0 == ids.len() {
            return Ok(());
        }
        env.store().read(&ids[0]).await?;
        Ok(())
    }

    check!(guarded, first);
    check!(early, first);
}

#[test]
fn a_loop_can_end_after_its_first_operation() {
    #[effect]
    #[requires(Store)]
    #[effects(Read = at_most(ids.len()))]
    #[expect(clippy::never_loop, reason = "the loop ends after one operation")]
    async fn once(ids: &[u64]) -> Result<(), String> {
        for id in ids {
            env.store().read(id).await?;
            break;
        }
        Ok(())
    }

    #[effect]
    #[requires(Store)]
    #[effects(Read = at_most(ids.len()))]
    async fn find_first(ids: &[u64]) -> Result<(), String> {
        for id in ids {
            if id % 2 == 1 {
                env.store().read(id).await?;
                return Ok(());
            }
        }
        Ok(())
    }

    #[effect]
    #[requires(Store)]
    #[effects(Read = at_most(3 * ids.len()))]
    async fn retry(ids: &[u64]) -> Result<(), String> {
        'ids: for id in ids {
            for _ in 0..3 {
                if env.store().read(id).await.is_ok() {
                    break 'ids;
                }
            }
        }
        Ok(())
    }

    check!(once, first);
    check!(find_first, |ids: &[u64], failure| {
        let odd: Vec<_> = ids.iter().copied().filter(|id| id % 2 == 1).collect();
        first(&odd, failure)
    });
    check!(retry, |ids: &[u64], failure: Option<u64>| {
        let mut reads = vec![
            0;
            if failure == Some(0) {
                3
            } else {
                ids.len().min(1)
            }
        ];
        if failure == Some(0) && ids.len() > 1 {
            reads.push(1);
        }
        (reads, true)
    });
}

#[test]
fn a_comparison_with_a_literal_shows_how_many_elements_there_are() {
    #[effect]
    #[requires(Store)]
    #[effects(Read = at_most(ids.len()))]
    async fn two(ids: &[u64]) -> Result<(), String> {
        if ids.len() >= 2 {
            env.store().read(&ids[0]).await?;
            env.store().read(&ids[1]).await?;
        }
        Ok(())
    }

    #[effect]
    #[requires(Store)]
    #[effects(on_ok(Read = at_most(2 * ids.len())), on_err(Read = at_most(2 * ids.len())))]
    async fn one_more(ids: &[u64]) -> Result<(), String> {
        if ids.len() < 3 {
            return Ok(());
        }
        read_all(ids).await?;
        for index in 0..3 {
            env.store().read(&ids[index]).await?;
        }
        Ok(())
    }

    check!(two, |ids: &[u64], failure| match ids {
        [_, _, ..] => until(&ids[..2], failure),
        _ => (Vec::new(), true),
    });
    check!(one_more, |ids: &[u64], failure| match ids {
        [_, _, _, ..] => until(&[ids, &ids[..3]].concat(), failure),
        _ => (Vec::new(), true),
    });
}

#[test]
fn a_literal_can_be_far_away_from_the_others() {
    #[effect]
    #[requires(Store)]
    #[effects(on_ok(Read = exactly(ids.len())), on_err(Read = at_most(ids.len())))]
    async fn rotated(ids: &[u64]) -> Result<(), String> {
        if ids.len() < 9 {
            return read_all(ids).await;
        }
        let (start, end) = ids.split_at(9);
        read_all(end).await?;
        read_all(start).await
    }

    for length in 0..12_u64 {
        let ids: Vec<u64> = (0..length).collect();
        let (reads, is_ok) = observe!(rotated(&ids), None);
        assert_eq!((reads.len(), is_ok), (ids.len(), true));
    }
}

#[test]
fn a_part_of_a_slice_has_the_rest_of_its_length() {
    #[effect]
    #[requires(Store)]
    #[effects(on_ok(Read = exactly(ids.len())), on_err(Read = at_most(ids.len())))]
    async fn index(ids: &[u64]) -> Result<(), String> {
        if ids.is_empty() {
            return Ok(());
        }
        env.store().read(&ids[0]).await?;
        read_all(&ids[1..]).await
    }

    #[effect]
    #[requires(Store)]
    #[effects(on_ok(Read = exactly(ids.len())), on_err(Read = at_most(ids.len())))]
    async fn alias(ids: &[u64]) -> Result<(), String> {
        if ids.len() < 2 {
            return read_all(ids).await;
        }
        let (start, ids) = (&ids[..=1], &ids[2..]);
        let _ = (start, ids);
        Err("a pattern hides what the slices are".to_owned())
    }

    #[effect]
    #[requires(Store)]
    #[effects(on_ok(Read = exactly(ids.len())), on_err(Read = at_most(ids.len())))]
    async fn aliases(ids: &[u64]) -> Result<(), String> {
        if ids.len() < 2 {
            return read_all(ids).await;
        }
        let start = &ids[..=1];
        let ids = &ids[1..];
        let ids = &ids[1..];
        read_all(start).await?;
        for id in ids.iter() {
            env.store().read(id).await?;
        }
        Ok(())
    }

    check!(index, until);
    check!(aliases, until);
    check!(alias, |ids: &[u64], failure| match ids {
        [_, _, ..] => (Vec::new(), false),
        _ => until(ids, failure),
    });
}

#[test]
fn a_slice_can_be_taken_apart() {
    #[effect]
    #[requires(Store)]
    #[effects(on_ok(Read = exactly(ids.len())), on_err(Read = at_most(ids.len())))]
    async fn head_and_tail(ids: &[u64]) -> Result<(), String> {
        let Some((head, tail)) = ids.split_first() else {
            return Ok(());
        };
        env.store().read(head).await?;
        if let Some((next, tail)) = tail.split_first() {
            env.store().read(next).await?;
            read_all(tail).await?;
        }
        Ok(())
    }

    #[effect]
    #[requires(Store)]
    #[effects(on_ok(Read = exactly(ids.len())), on_err(Read = at_most(ids.len())))]
    async fn last(ids: &[u64]) -> Result<(), String> {
        match ids.split_last() {
            None => Ok(()),
            Some((last, rest)) => {
                read_all(rest).await?;
                env.store().read(last).await?;
                Ok(())
            }
        }
    }

    #[effect]
    #[requires(Store)]
    #[effects(on_ok(Read = exactly(ids.len())), on_err(Read = at_most(ids.len())))]
    async fn branches(ids: &[u64]) -> Result<(), String> {
        if let Some((head, tail)) = ids.split_first() {
            env.store().read(head).await?;
            read_all(tail).await
        } else {
            Ok(())
        }
    }

    #[effect]
    #[requires(Store)]
    #[effects(Read = at_most(ids.len()))]
    async fn middle(ids: &[u64]) -> Result<(), String> {
        if let Some(third) = ids.get(2) {
            let (start, end) = ids.split_at(2);
            read_all(end).await?;
            read_all(start).await?;
            let _ = third;
        } else if let Some(id) = ids.first() {
            env.store().read(id).await?;
        }
        Ok(())
    }

    check!(head_and_tail, until);
    check!(last, until);
    check!(branches, until);
    check!(middle, |ids: &[u64], failure| match ids {
        [start @ .., _] if start.len() >= 2 => until(&[&ids[2..], &ids[..2]].concat(), failure),
        _ => first(ids, failure),
    });
}

#[test]
fn a_function_that_panics_has_kept_its_contract_until_then() {
    #[effect]
    #[requires(Store)]
    #[effects(Read = at_most(ids.len()))]
    async fn unchecked(ids: &[u64]) -> Result<(), String> {
        env.store().read(&ids[1]).await?;
        read_all(&ids[1..]).await
    }

    for length in 0..5_u64 {
        let ids: Vec<u64> = (0..length).collect();
        let app = App {
            log: Log::default(),
        };
        let run = || block_on(unchecked(&ids).run_with(&app));
        let result = catch_unwind(AssertUnwindSafe(run));
        assert_eq!(result.is_ok(), length >= 2);
        let expected = if length < 2 { 0 } else { ids.len() };
        assert_eq!(app.log.ids.into_inner().len(), expected);
    }
}

#[test]
fn an_array_has_a_length() {
    #[effect]
    #[requires(Store)]
    #[effects(on_ok(Read = exactly(ids.len())), on_err(Read = at_most(ids.len())))]
    async fn borrowed<const N: usize>(ids: &[u64; N]) -> Result<(), String> {
        let Some(id) = ids.first() else {
            return Ok(());
        };
        env.store().read(id).await?;
        read_all(&ids[1..]).await
    }

    #[effect]
    #[requires(Store)]
    #[effects(Read = at_most(2 * ids.len()))]
    async fn owned(ids: [u64; 3]) -> Result<(), String> {
        for id in ids {
            env.store().read(&id).await?;
        }
        borrowed(&ids).await
    }

    assert_eq!(observe!(borrowed(&[]), None), (vec![], true));
    assert_eq!(observe!(borrowed(&[0]), None), (vec![0], true));
    assert_eq!(observe!(borrowed(&[0, 1, 2]), Some(1)), (vec![0, 1], false));
    assert_eq!(
        observe!(owned([0, 1, 2]), None),
        (vec![0, 1, 2, 0, 1, 2], true)
    );
}

#[cfg(feature = "alloc")]
#[test]
fn a_vector_has_a_length() {
    #[effect]
    #[requires(Store)]
    #[effects(on_ok(Read = exactly(ids.len())), on_err(Read = at_most(ids.len())))]
    async fn borrowed(ids: &Vec<u64>) -> Result<(), String> {
        if ids.len() == 1 {
            env.store().read(&ids[0]).await?;
            return Ok(());
        }
        for id in ids.iter() {
            env.store().read(id).await?;
        }
        Ok(())
    }

    #[effect]
    #[requires(Store)]
    #[effects(on_ok(Read = exactly(3 * ids.len())), on_err(Read = at_most(3 * ids.len())))]
    async fn owned(ids: Vec<u64>) -> Result<(), String> {
        borrowed(&ids).await?;
        read_all(ids.as_slice()).await?;
        for id in ids {
            env.store().read(&id).await?;
        }
        Ok(())
    }

    check!(borrowed, until);
    check!(
        |ids: &Vec<u64>| owned(ids.clone()),
        |ids: &[u64], failure| { until(&[ids, ids, ids].concat(), failure) }
    );
}
