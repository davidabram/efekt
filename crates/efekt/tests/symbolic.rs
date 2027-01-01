//! Contracts that depend on the lengths of slices.
//!
//! The compiler checks each contract for all lengths. The tests count what the functions do for some of
//! them, including 0, so that a contract that is too generous or too narrow would be noticed.

use std::cell::Cell;

use efekt::{Computation, Effect, Environment, effect, service};
use pollster::block_on;

struct Read;
struct Write;
struct Network;

#[derive(Clone, Copy)]
struct Item {
    is_valid: bool,
    notify: bool,
}

#[service]
trait Database {
    #[emits(Read)]
    async fn read(&self, item: &Item) -> Result<u64, ()>;
    #[emits(Write)]
    async fn write(&self, item: &Item) -> Result<(), ()>;
}

#[service]
trait NetworkClient {
    #[emits(Network)]
    async fn send(&self, item: &Item) -> Result<(), ()>;
}

#[derive(Default)]
struct Counter {
    reads: Cell<usize>,
    writes: Cell<usize>,
    messages: Cell<usize>,
}

impl Counter {
    fn count(count: &Cell<usize>, item: Item) -> Result<(), ()> {
        count.set(count.get() + 1);
        if item.is_valid { Ok(()) } else { Err(()) }
    }
}

impl Database for Counter {
    async fn read(&self, item: &Item) -> Result<u64, ()> {
        Self::count(&self.reads, *item).map(|()| 1)
    }

    async fn write(&self, item: &Item) -> Result<(), ()> {
        Self::count(&self.writes, *item)
    }
}

impl NetworkClient for Counter {
    async fn send(&self, item: &Item) -> Result<(), ()> {
        Self::count(&self.messages, *item)
    }
}

#[derive(Environment)]
struct App {
    #[provides(Database, NetworkClient)]
    counter: Counter,
}

const VALID: Item = Item {
    is_valid: true,
    notify: false,
};
const INVALID: Item = Item {
    is_valid: false,
    ..VALID
};
const NOTIFYING: Item = Item {
    notify: true,
    ..VALID
};

/// Runs a function, and returns its result with the numbers of reads, writes and messages.
macro_rules! observed {
    ($call:expr) => {{
        let app = App {
            counter: Counter::default(),
        };
        let result = block_on($call.run_with(&app));
        let Counter {
            reads,
            writes,
            messages,
        } = app.counter;
        (result, [reads, writes, messages].map(Cell::into_inner))
    }};
}

#[effect]
#[requires(Database, NetworkClient)]
#[effects(
    Read = exactly(items.len()),
    Write = exactly(items.len() * 2),
    Network = at_most(items.len() + 1),
)]
async fn process(items: &[Item]) -> Result<(), ()> {
    for item in items {
        let _ = env.database().read(item).await;
        let _ = env.database().write(item).await;
        let _ = env.database().write(item).await;

        if item.notify {
            let _ = env.network_client().send(item).await;
        }
    }

    Ok(())
}

#[test]
fn a_contract_holds_for_every_length() {
    for length in 0..4 {
        let items = vec![VALID; length];
        assert_eq!(
            observed!(process(&items)),
            (Ok(()), [length, length * 2, 0])
        );
        let items = vec![NOTIFYING; length];
        let counts = [length, length * 2, length];
        assert_eq!(observed!(process(&items)), (Ok(()), counts));
    }
}

#[effect]
#[requires(Database)]
#[effects(on_ok(Read = exactly(items.len())), on_err(Read = at_most(items.len())))]
async fn read_all(items: &[Item]) -> Result<u64, ()> {
    let mut total = 0;
    for item in items.iter() {
        total += env.database().read(item).await?;
    }
    Ok(total)
}

#[effect]
#[requires(Database)]
#[effects(on_ok(Write = exactly(items.len() + 1)), on_err(Write = between(1, 1 + items.len())))]
async fn write_all(items: &[Item]) -> Result<(), ()> {
    env.database().write(&VALID).await?;
    for index in 0..items.len() {
        env.database().write(&items[index]).await?;
    }
    Ok(())
}

#[test]
fn a_contract_can_depend_on_the_length_and_the_outcome() {
    assert_eq!(observed!(read_all(&[])), (Ok(0), [0, 0, 0]));
    assert_eq!(observed!(read_all(&[VALID; 3])), (Ok(3), [3, 0, 0]));
    let items = [VALID, INVALID, VALID];
    assert_eq!(observed!(read_all(&items)), (Err(()), [2, 0, 0]));
    assert_eq!(observed!(write_all(&[])), (Ok(()), [0, 1, 0]));
    assert_eq!(observed!(write_all(&items)), (Err(()), [0, 3, 0]));
}

mod renamed {
    use super::{Database, HasDatabase, Item, Read, Write, read_all, write_all};
    use efekt::effect;

    #[effect]
    #[requires(Database)]
    #[effects(
        on_ok(Read = exactly(records.len() * 2)),
        on_err(Read = at_most(records.len() + records.len())),
    )]
    pub async fn read_twice<'a>(records: &'a [Item]) -> Result<u64, ()> {
        let first = read_all(records).await?;
        Ok(first + super::read_all(records).await?)
    }

    #[effect]
    #[requires(Database)]
    #[effects(
        on_ok(Read = exactly(sources.len()), Write = exactly(targets.len() + 1)),
        on_err(Read = at_most(sources.len()), Write = at_most(1 + targets.len())),
    )]
    pub async fn copy(sources: &[Item], _: u8, targets: &[Item]) -> Result<(), ()> {
        read_all(sources).await?;
        write_all(targets).await
    }

    #[effect]
    #[requires(Database)]
    #[effects(
        Read = at_most(last.len()),
        Write = at_most(first.len() + 1),
    )]
    pub async fn reordered(first: &[Item], last: &[Item]) -> Result<(), ()> {
        copy(last, 0, first).await
    }
}

#[test]
fn callers_replace_the_lengths_by_those_of_their_arguments() {
    let counts = [4, 0, 0];
    assert_eq!(observed!(renamed::read_twice(&[VALID; 2])), (Ok(4), counts));
    for (first, last) in [(0, 0), (0, 2), (3, 0), (1, 2)] {
        let call = renamed::reordered(&[VALID; 3][..first], &[VALID; 3][..last]);
        assert_eq!(observed!(call), (Ok(()), [last, first + 1, 0]));
    }
}

mod equivalent {
    use super::*;

    #[effect]
    #[requires(Database)]
    #[effects(Read = exactly((items.len()) * (1 + 2) + 0 * items.len() + 1))]
    pub async fn nested(items: &[Item]) -> Result<(), ()> {
        let _ = env.database().read(&VALID).await;
        for item in items {
            for _ in 0..3 {
                let _ = env.database().read(item).await;
            }
        }
        Ok(())
    }

    #[effect]
    #[requires(Database)]
    #[effects(Read = exactly(1 + items.len() + items.len() * 2))]
    pub async fn sequential(items: &[Item]) -> Result<(), ()> {
        nested(items).await
    }

    #[effect]
    #[requires(Database)]
    #[effects(Read = exactly(3 * items.len() + 1))]
    pub async fn swapped(items: &[Item]) -> Result<(), ()> {
        for _ in 0..3 {
            for item in items {
                let _ = env.database().read(item).await;
            }
        }
        let _ = env.database().read(&VALID).await;
        Ok(())
    }
}

#[test]
fn equal_numbers_are_interchangeable() {
    for length in 0..4 {
        let items = vec![VALID; length];
        let expected = (Ok(()), [length * 3 + 1, 0, 0]);
        assert_eq!(observed!(equivalent::nested(&items)), expected);
        assert_eq!(observed!(equivalent::sequential(&items)), expected);
        assert_eq!(observed!(equivalent::swapped(&items)), expected);
    }
}

#[effect]
#[requires(Database)]
#[effects(Read = between(valid.len(), valid.len() + other.len()), Write = unlimited)]
async fn stops_early(valid: &[Item], other: &[Item]) -> Result<(), ()> {
    for item in valid {
        let _ = env.database().read(item).await;
    }
    'items: for item in other {
        for _ in 0..1 {
            if env.database().read(item).await.is_err() {
                break 'items;
            }
        }
    }
    for item in valid {
        for other in other {
            if item.is_valid && other.is_valid {
                env.database().write(other).await?;
            }
        }
    }
    Ok(())
}

#[test]
fn jumps_and_products_are_bounded_where_possible() {
    let other = [VALID, INVALID, VALID];
    assert_eq!(observed!(stops_early(&[], &other)), (Ok(()), [2, 0, 0]));
    let result = observed!(stops_early(&[VALID; 2], &other));
    assert_eq!(result, (Ok(()), [4, 4, 0]));
}

#[effect]
#[requires(Database)]
#[effects(Read = exactly(items.len() + r#type.len()))]
async fn aliases<T: Copy + Into<u64>>(items: &[Item], r#type: &[T]) -> Result<u64, ()> {
    let same = items;
    let items = r#type;
    let mut total = 0;
    for &number in items {
        let _ = env.database().read(&VALID).await;
        total += number.into();
    }
    {
        let items: &[_] = same;
        for item in items {
            let _ = env.database().read(item).await;
        }
    }
    Ok(total)
}

#[test]
fn another_name_for_a_slice_has_the_same_length() {
    let result = observed!(aliases(&[VALID; 2], &[7_u32, 8, 9]));
    assert_eq!(result, (Ok(24), [5, 0, 0]));
}

trait Repository {
    fn load<R: HasDatabase>(
        _: &[Item],
        items: &[Item],
    ) -> Effect<impl Computation<R, Output = (), Error = ()>>;
}

struct Remote;

impl Remote {
    #[effect]
    #[requires(Database)]
    #[effects(Read = exactly(items.len()))]
    async fn fetch(_: &[Item], items: &[Item]) -> Result<(), ()> {
        for item in items {
            let _ = env.database().read(item).await;
        }
        Ok(())
    }
}

impl Repository for Remote {
    #[effect(env = "env: R")]
    #[requires(Database)]
    #[effects(Read = exactly(items.len() * 2))]
    async fn load<R>(others: &[Item], items: &[Item]) -> Result<(), ()> {
        let _ = Self::fetch(others, items).await;
        Remote::fetch(others, items).await
    }
}

mod exported {
    pub use super::renamed::copy as duplicate;
}

#[effect]
#[requires(Database)]
#[effects(
    Read = at_most(first.len() * 2 + last.len() * 4),
    Write = at_most(last.len() + 1),
)]
async fn by_other_paths(first: &[Item], last: &[Item]) -> Result<(), ()> {
    use exported::duplicate as again;

    let _ = Remote::fetch(last, first).await;
    let _ = Remote::load(first, last).await;
    let _ = <Remote as Repository>::load(first, last).await;
    again(first, 0, last).await
}

#[effect]
#[requires(Database)]
#[effects(Read = at_most(items.len()), Write = at_most(items.len() + 1))]
async fn same_argument_twice(items: &[Item]) -> Result<(), ()> {
    exported::duplicate(items, 0, items).await
}

#[effect]
#[requires(Database)]
#[effects(Read = exactly(1))]
async fn read_valid() -> Result<(), ()> {
    env.database().read(&VALID).await.map(drop)
}

/// Nothing but the call tells what `L` is.
fn labeled<L, T>(label: L, operation: T) -> T {
    drop(label);
    operation
}

#[effect]
#[requires(Database)]
#[effects(Read = exactly(items.len() + 1))]
async fn through_a_generic_function(items: &[Item]) -> Result<(), ()> {
    let _ = Remote::fetch(&[], items).await;
    labeled(items, read_valid()).await
}

#[test]
fn other_functions_can_take_slices_as_well() {
    let result = observed!(through_a_generic_function(&[VALID; 2]));
    assert_eq!(result, (Ok(()), [3, 0, 0]));
}

#[test]
fn the_path_to_a_function_makes_no_difference() {
    for (first, last) in [(0, 0), (3, 0), (0, 2), (1, 2)] {
        let call = by_other_paths(&[VALID; 3][..first], &[VALID; 3][..last]);
        assert_eq!(
            observed!(call),
            (Ok(()), [first * 2 + last * 4, last + 1, 0])
        );
        let call = same_argument_twice(&[VALID; 3][..last]);
        assert_eq!(observed!(call), (Ok(()), [last, last + 1, 0]));
    }
}

#[effect]
#[requires(Database)]
#[effects(Read = exactly(items.len()))]
async fn last_valid(items: &[Item]) -> Result<Option<&Item>, ()> {
    let mut last = None;
    for item in items {
        if env.database().read(item).await.is_ok() {
            last = Some(item);
        }
    }
    Ok(last)
}

#[test]
fn a_function_can_return_a_part_of_the_slice() {
    let items = [VALID, INVALID];
    let (last, counts) = observed!(last_valid(&items));
    assert!(std::ptr::eq(last.unwrap().unwrap(), &raw const items[0]));
    assert_eq!(counts, [2, 0, 0]);
}

/// Methods with the names of those of slices, which never apply to slices.
trait Misleading {
    fn len(&self) -> usize {
        100
    }

    fn iter(&self) -> std::ops::Range<u8> {
        0..100
    }
}

impl<T> Misleading for [T] {}
impl<T> Misleading for &[T] {}

#[effect]
#[requires(Database)]
#[effects(Read = exactly(items.len() * 2))]
async fn misled(items: &[Item]) -> Result<(), ()> {
    for item in items.iter() {
        let _ = env.database().read(item).await;
    }
    for index in 0..items.len() {
        let _ = env.database().read(&items[index]).await;
    }
    Ok(())
}

#[test]
fn methods_of_other_traits_do_not_count() {
    assert_eq!(Misleading::len([VALID; 3].as_slice()), 100);
    assert_eq!(Misleading::iter([VALID; 3].as_slice()).len(), 100);
    assert_eq!(observed!(misled(&[VALID; 3])), (Ok(()), [6, 0, 0]));
}

#[effect]
#[requires(Database)]
#[effects(Read = exactly(items.len() * 1_000_000))]
async fn large(items: &[Item]) -> Result<(), ()> {
    for item in items {
        for _ in 0..1_000_000 {
            let _ = env.database().read(item).await;
        }
    }
    Ok(())
}

/// A database that several threads can share.
struct Shared;

impl Database for Shared {
    async fn read(&self, _: &Item) -> Result<u64, ()> {
        Ok(1)
    }

    async fn write(&self, _: &Item) -> Result<(), ()> {
        Ok(())
    }
}

#[test]
fn futures_can_move_to_other_threads() {
    #[derive(Environment)]
    struct App {
        #[provides(Database)]
        database: Shared,
    }

    let (app, items) = (App { database: Shared }, [VALID; 2]);
    let future = renamed::read_twice(&items).run_with(&app);
    let result = std::thread::scope(|scope| scope.spawn(|| block_on(future)).join());
    assert_eq!(result.expect("no panic"), Ok(4));
}

#[test]
fn large_factors_and_futures_cost_nothing() {
    #[effect]
    #[requires(Database)]
    async fn ungraded(items: &[Item]) -> Result<(), ()> {
        for item in items {
            for _ in 0..1_000_000 {
                let _ = env.database().read(item).await;
            }
        }
        Ok(())
    }

    let app = App {
        counter: Counter::default(),
    };
    let items = [VALID];
    assert_eq!(observed!(large(&[])), (Ok(()), [0, 0, 0]));
    let (graded, ungraded) = (
        large(&items).run_with(&app),
        ungraded(&items).run_with(&app),
    );
    assert_eq!(size_of_val(&graded), size_of_val(&ungraded));
}

/// The generated code names the function of a call again, but only where the user does.
#[test]
#[deny(deprecated, unfulfilled_lint_expectations)]
fn attributes_of_a_statement_apply_to_the_functions_in_it() {
    #[deprecated(since = "1.0.0")]
    #[effect]
    #[requires(Database)]
    #[effects(Read = exactly(items.len()))]
    async fn old(items: &[Item]) -> Result<(), ()> {
        for item in items {
            let _ = env.database().read(item).await;
        }
        Ok(())
    }

    #[effect]
    #[requires(Database)]
    #[effects(Read = unlimited)]
    async fn caller(items: &[Item]) -> Result<u32, ()> {
        #[allow(deprecated)]
        old(items).await?;
        #[expect(deprecated)]
        let result = old(items).await;
        let mut count = 0;
        #[expect(deprecated)]
        while count < 2 && old(items).await.is_ok() {
            count += 1;
        }
        result.map(|()| count)
    }

    let app = App {
        counter: Counter::default(),
    };
    assert_eq!(block_on(caller(&[VALID; 3]).run_with(&app)), Ok(2));
    assert_eq!(app.counter.reads.get(), 12);
}
