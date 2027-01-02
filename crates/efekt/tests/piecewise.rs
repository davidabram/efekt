//! Contracts with `min`, `saturating_sub` and named constants.
//!
//! The compiler checks each contract for all lengths. The tests count what the functions do for lengths on both
//! sides of each limit, and compare that with the same calculation at run time.

use std::cell::{Cell, RefCell};

use efekt::{Environment, effect, service};
use pollster::block_on;

struct Read;
struct Write;

#[service]
trait Store {
    #[emits(Read)]
    async fn read(&self, id: u64) -> Result<u64, String>;

    #[emits(Write)]
    async fn write(&self, id: u64) -> Result<u64, String>;
}

/// Remembers the elements that are read and written, and fails at one of them.
#[derive(Default)]
struct Log {
    reads: RefCell<Vec<u64>>,
    writes: RefCell<Vec<u64>>,
    failure: Cell<Option<u64>>,
}

impl Log {
    fn record(&self, log: &RefCell<Vec<u64>>, id: u64) -> Result<u64, String> {
        log.borrow_mut().push(id);
        if self.failure.get() == Some(id) {
            Err(format!("{id} is missing"))
        } else {
            Ok(id)
        }
    }
}

impl Store for Log {
    async fn read(&self, id: u64) -> Result<u64, String> {
        self.record(&self.reads, id)
    }

    async fn write(&self, id: u64) -> Result<u64, String> {
        self.record(&self.writes, id)
    }
}

#[derive(Default, Environment)]
struct App {
    #[provides(Store)]
    log: Log,
}

/// Greater than every limit in these tests.
const LENGTHS: u64 = 36;

/// Runs a function for slices of each length, and compares the number of reads and writes.
macro_rules! check {
    ($(|$ids:ident| $call:expr => $reads:expr, $writes:expr;)*) => {$(
        for length in 0..LENGTHS {
            let $ids: &[u64] = &(0..length).collect::<Vec<_>>();
            let app = App::default();
            block_on($call.run_with(&app)).unwrap();
            let counts = (app.log.reads.borrow().len(), app.log.writes.borrow().len());
            assert_eq!(counts, ($reads, $writes), "{} for {length}", stringify!($call));
        }
    )*};
}

const PAGE: usize = 20;
const OFFSET: usize = 10;

mod settings {
    pub const BATCH: usize = 7;

    pub struct Limits;

    impl Limits {
        pub const RETRIES: usize = 3;
    }
}

use settings::{BATCH as GROUP, Limits};

#[effect]
#[requires(Store)]
#[effects(Read = exactly(ids.len().min(10)))]
async fn first_ten(ids: &[u64]) -> Result<(), String> {
    for id in ids.iter().take(10) {
        let _ = env.store().read(*id).await;
    }
    Ok(())
}

#[test]
fn windows_have_exact_numbers() {
    #[effect]
    #[requires(Store)]
    #[effects(Read = exactly(ids.len().saturating_sub(10)))]
    async fn without_ten(ids: &[u64]) -> Result<(), String> {
        for id in ids.iter().skip(10) {
            let _ = env.store().read(*id).await;
        }
        Ok(())
    }

    #[effect]
    #[requires(Store)]
    #[effects(Read = exactly(ids.len().saturating_sub(10).min(20)))]
    async fn page(ids: &[u64]) -> Result<(), String> {
        for id in ids.iter().skip(10).take(20) {
            let _ = env.store().read(*id).await;
        }
        Ok(())
    }

    #[effect]
    #[requires(Store)]
    #[effects(Read = exactly(ids.len().min(30).saturating_sub(10)))]
    async fn same_page(ids: &[u64]) -> Result<(), String> {
        for id in ids.iter().take(30).skip(10) {
            let _ = env.store().read(*id).await;
        }
        Ok(())
    }

    check! {
        |ids| first_ten(ids) => ids.len().min(10), 0;
        |ids| without_ten(ids) => ids.len().saturating_sub(10), 0;
        |ids| page(ids) => ids.len().saturating_sub(10).min(20), 0;
        |ids| same_page(ids) => ids.len().min(30).saturating_sub(10), 0;
    }
}

#[test]
fn windows_add_up() {
    #[effect]
    #[requires(Store)]
    #[effects(Read = exactly(ids.len()), Write = exactly(ids.len().min(4) + ids.len().saturating_sub(4)))]
    async fn halves(ids: &[u64]) -> Result<(), String> {
        for id in ids.iter().take(10) {
            let _ = env.store().read(*id).await;
        }
        for id in ids.iter().skip(10) {
            let _ = env.store().read(*id).await;
        }
        for id in ids {
            let _ = env.store().write(*id).await;
        }
        Ok(())
    }

    #[effect]
    #[requires(Store)]
    #[effects(Read = exactly(ids.len().saturating_sub(5).min(10) * 2 + 1))]
    async fn weighted(ids: &[u64]) -> Result<(), String> {
        let _ = env.store().read(0).await;
        for id in ids.iter().skip(5).take(10) {
            let _ = env.store().read(*id).await;
            let _ = env.store().read(*id).await;
        }
        Ok(())
    }

    #[effect]
    #[requires(Store)]
    #[effects(Read = exactly(ids.len().min(10) + others.len().min(20)))]
    async fn both(ids: &[u64], others: &[u64]) -> Result<(), String> {
        for id in ids.iter().take(10) {
            let _ = env.store().read(*id).await;
        }
        for id in others.iter().take(20) {
            let _ = env.store().read(*id).await;
        }
        Ok(())
    }

    check! {
        |ids| halves(ids) => ids.len(), ids.len();
        |ids| weighted(ids) => ids.len().saturating_sub(5).min(10) * 2 + 1, 0;
        |ids| both(ids, &[7; 15]) => ids.len().min(10) + 15, 0;
        |ids| both(&[7; 15], ids) => 10 + ids.len().min(20), 0;
    }
}

/// A constant limit and a length, or a product of two lengths one of which has a limit.
#[test]
fn budgets_can_be_mixed() {
    #[effect]
    #[requires(Store)]
    #[effects(Read = at_most(10), Write = exactly(ids.len()))]
    async fn mixed(ids: &[u64]) -> Result<(), String> {
        for id in ids.iter().take(10) {
            let _ = env.store().read(*id).await;
        }
        for id in ids {
            let _ = env.store().write(*id).await;
        }
        Ok(())
    }

    #[effect]
    #[requires(Store)]
    #[effects(Read = at_most(pages.len() * 10), Write = at_most(70))]
    async fn nested(pages: &[u64], ids: &[u64]) -> Result<(), String> {
        for _ in pages {
            for id in ids.iter().take(10) {
                let _ = env.store().read(*id).await;
            }
        }
        for _ in pages.iter().take(7) {
            let _ = first_ten_written(ids).await;
        }
        Ok(())
    }

    #[effect]
    #[requires(Store)]
    #[effects(Write = at_most(ids.len().min(1_000_000).min(10)))]
    async fn first_ten_written(ids: &[u64]) -> Result<(), String> {
        for id in ids.iter().take(10) {
            env.store().write(*id).await?;
        }
        Ok(())
    }

    check! {
        |ids| mixed(ids) => ids.len().min(10), ids.len();
        |ids| nested(&[1; 9], ids) => 9 * ids.len().min(10), 7 * ids.len().min(10);
    }
}

/// The macro does not know the limit, so nothing but the type of the product says that it is linear.
#[test]
fn a_constant_limits_a_product() {
    #[effect]
    #[requires(Store)]
    #[effects(Read = at_most(pages.len() * OFFSET * 2), Write = at_most(pages.len() * GROUP))]
    async fn nested(pages: &[u64], ids: &[u64]) -> Result<(), String> {
        for _ in pages {
            for id in ids.iter().take(OFFSET) {
                env.store().read(*id).await?;
                env.store().read(*id).await?;
            }
        }
        for _ in ids.iter().take(GROUP) {
            for id in pages {
                env.store().write(*id).await?;
            }
        }
        Ok(())
    }

    check! {
        |ids| nested(&[1; 9], ids) => 9 * ids.len().min(OFFSET) * 2, 9 * ids.len().min(GROUP);
        |ids| nested(ids, &[1; 9]) => ids.len() * 9 * 2, ids.len() * GROUP;
    }
}

/// With so many limits, there are more cases than the description can have. Nothing gets lost in a case that
/// stands for several of them.
#[test]
fn more_windows_than_cases() {
    #[effect]
    #[requires(Store)]
    #[effects(
        Read = exactly(
            ids.len().min(3) + ids.len().saturating_sub(5).min(4) + ids.len().saturating_sub(12).min(5)
                + others.len().min(6) + others.len().saturating_sub(9).min(7)
        ),
        Write = exactly(ids.len().saturating_sub(21)),
    )]
    async fn windows(ids: &[u64], others: &[u64]) -> Result<(), String> {
        for id in ids.iter().take(3) {
            let _ = env.store().read(*id).await;
        }
        for id in ids.iter().skip(5).take(4) {
            let _ = env.store().read(*id).await;
        }
        for id in ids.iter().skip(12).take(5) {
            let _ = env.store().read(*id).await;
        }
        for id in others.iter().take(6) {
            let _ = env.store().read(*id).await;
        }
        for id in others.iter().skip(9).take(7) {
            let _ = env.store().read(*id).await;
        }
        for id in ids.iter().skip(21) {
            let _ = env.store().write(*id).await;
        }
        Ok(())
    }

    fn first(length: usize) -> usize {
        length.min(3) + length.saturating_sub(5).min(4) + length.saturating_sub(12).min(5)
    }

    fn second(length: usize) -> usize {
        length.min(6) + length.saturating_sub(9).min(7)
    }

    check! {
        |ids| windows(ids, &[0; 11]) => first(ids.len()) + second(11), ids.len().saturating_sub(21);
        |ids| windows(&[0; 14], ids) => first(14) + second(ids.len()), 0;
    }
}

#[test]
fn parts_of_a_slice_have_their_own_limits() {
    #[effect]
    #[requires(Store)]
    #[effects(Read = exactly(ids.len().saturating_sub(1).min(10)))]
    async fn range(ids: &[u64]) -> Result<(), String> {
        if ids.is_empty() {
            return Ok(());
        }
        let tail = &ids[1..];
        first_ten(tail).await
    }

    #[effect]
    #[requires(Store)]
    #[effects(Read = exactly(ids.len().saturating_sub(1).min(10)))]
    async fn pattern(ids: &[u64]) -> Result<(), String> {
        let [_, tail @ ..] = ids else {
            return Ok(());
        };
        first_ten(tail).await
    }

    #[effect]
    #[requires(Store)]
    #[effects(Read = exactly(ids.len().saturating_sub(1).min(10)))]
    async fn split(ids: &[u64]) -> Result<(), String> {
        if let Some((_, tail)) = ids.split_first() {
            first_ten(tail).await?;
        }
        Ok(())
    }

    /// The length of the part is unknown, but the limit remains.
    #[effect]
    #[requires(Store)]
    #[effects(Read = at_most(10))]
    async fn unknown(ids: &[u64]) -> Result<(), String> {
        first_ten(&ids[ids.len() / 2..]).await
    }

    check! {
        |ids| range(ids) => ids.len().saturating_sub(1).min(10), 0;
        |ids| pattern(ids) => ids.len().saturating_sub(1).min(10), 0;
        |ids| split(ids) => ids.len().saturating_sub(1).min(10), 0;
        |ids| unknown(ids) => ids.len().div_ceil(2).min(10), 0;
    }
}

#[test]
fn constants_can_have_names() {
    #[effect]
    #[requires(Store)]
    #[effects(Read = exactly(ids.len().saturating_sub(OFFSET).min(PAGE)))]
    async fn page(ids: &[u64]) -> Result<(), String> {
        for id in ids.iter().skip(OFFSET).take(PAGE) {
            let _ = env.store().read(*id).await;
        }
        Ok(())
    }

    /// The names in the contract and in the function are different, and the values are the same.
    #[effect]
    #[requires(Store)]
    #[effects(
        Read = exactly(ids.len().min(settings::BATCH) * Limits::RETRIES),
        Write = exactly(ids.len().saturating_sub(2 + 1).min(7)),
    )]
    async fn retries(ids: &[u64]) -> Result<(), String> {
        for id in ids.iter().take(7) {
            for _ in 0..3 {
                let _ = env.store().read(*id).await;
            }
        }
        for id in ids.iter().skip(Limits::RETRIES).take(GROUP) {
            let _ = env.store().write(*id).await;
        }
        Ok(())
    }

    /// The contract has the constant outside of the function, and the loop has the one inside.
    #[effect]
    #[requires(Store)]
    #[effects(Read = at_most(PAGE), Write = exactly(ids.len().min(PAGE)))]
    async fn shadowed(ids: &[u64]) -> Result<(), String> {
        for id in ids.iter().take(20) {
            let _ = env.store().write(*id).await;
        }
        {
            const PAGE: usize = 5;
            for id in ids.iter().filter(|id| *id % 2 == 0).take(PAGE) {
                let _ = env.store().read(*id).await;
            }
        }
        Ok(())
    }

    check! {
        |ids| page(ids) => ids.len().saturating_sub(OFFSET).min(PAGE), 0;
        |ids| retries(ids) => ids.len().min(7) * 3, ids.len().saturating_sub(3).min(7);
        |ids| shadowed(ids) => ids.len().div_ceil(2).min(5), ids.len().min(20);
    }
}

/// The macro does not look into `$limit`, and the constant in `hidden` is private.
#[test]
fn contracts_can_come_from_macros_and_modules() {
    macro_rules! page {
        ($name:ident, $limit:expr) => {
            #[effect]
            #[requires(Store)]
            #[effects(Read = exactly(ids.len().min($limit)))]
            async fn $name(ids: &[u64]) -> Result<(), String> {
                for id in ids.iter().take($limit) {
                    let _ = env.store().read(*id).await;
                }
                Ok(())
            }
        };
    }

    mod hidden {
        use super::{HasStore, Read, Store, effect};

        const LIMIT: usize = 4;

        #[effect]
        #[requires(Store)]
        #[effects(Read = exactly(ids.len().min(LIMIT)))]
        pub async fn page(ids: &[u64]) -> Result<(), String> {
            for id in ids.iter().take(LIMIT) {
                let _ = env.store().read(*id).await;
            }
            Ok(())
        }
    }

    page!(literal, 5);
    page!(constant, GROUP);
    page!(sum, 1 + 2);

    #[effect]
    #[requires(Store)]
    #[effects(Read = exactly(ids.len().min(5) + ids.len().min(7) + ids.len().min(3) + ids.len().min(4)))]
    async fn all(ids: &[u64]) -> Result<(), String> {
        let _ = literal(ids).await;
        let _ = constant(ids).await;
        let _ = sum(ids).await;
        hidden::page(ids).await
    }

    fn limited(length: usize) -> usize {
        [5, 7, 3, 4].map(|limit| length.min(limit)).iter().sum()
    }

    check! { |ids| all(ids) => limited(ids.len()), 0; }
}

/// A limit that no slice can reach, and one with more digits than the compiler calculates with.
#[test]
fn large_constants_change_nothing() {
    const LARGE: usize = 4_000_000_000;
    const MAXIMUM: usize = usize::MAX;

    #[effect]
    #[requires(Store)]
    #[effects(
        Read = at_most(ids.len().min(LARGE)),
        Write = at_most(ids.len()),
    )]
    async fn visit(ids: &[u64]) -> Result<(), String> {
        for id in ids.iter().take(LARGE) {
            let _ = env.store().read(*id).await;
        }
        for id in ids.iter().take(MAXIMUM) {
            let _ = env.store().write(*id).await;
        }
        Ok(())
    }

    check! { |ids| visit(ids) => ids.len(), ids.len(); }
}

/// An operation that fails has happened, and ends the loop.
#[test]
fn outcomes_can_have_limits() {
    #[effect]
    #[requires(Store)]
    #[effects(
        on_ok(Read = exactly(ids.len().min(PAGE)), Write = exactly(ids.len().min(3) * 2)),
        on_err(Read = at_most(ids.len().min(PAGE)), Write = at_most(ids.len().min(3) * 2)),
    )]
    async fn sync(ids: &[u64]) -> Result<(), String> {
        for id in ids.iter().take(PAGE) {
            env.store().read(*id).await?;
        }
        for id in ids.iter().take(3) {
            env.store().write(*id).await?;
            env.store().write(*id).await?;
        }
        Ok(())
    }

    for length in 0..LENGTHS {
        let ids: Vec<u64> = (0..length).collect();
        for failure in [None].into_iter().chain((0..length).map(Some)) {
            let app = App::default();
            app.log.failure.set(failure);
            let result = block_on(sync(&ids).run_with(&app));
            let (page, writes) = (ids.len().min(PAGE), ids.len().min(3) * 2);
            let failing = failure.and_then(|id| usize::try_from(id).ok());
            let failing = failing.filter(|position| *position < page);
            assert_eq!(result.is_ok(), failing.is_none());
            let reads = failing.map_or(page, |position| position + 1);
            assert_eq!(app.log.reads.borrow().len(), reads);
            let expected = if result.is_ok() { writes } else { 0 };
            assert_eq!(app.log.writes.borrow().len(), expected);
        }
    }
}
