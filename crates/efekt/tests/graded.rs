//! Compares the contracts of effectful functions with what the functions do.
//!
//! Each program runs once for every combination of decisions and failures. The occurrences that this
//! observes must be the ones in the contract, neither more nor fewer. The `ui` tests check the other
//! direction, that the compiler rejects narrower contracts.

use std::cell::{Cell, RefCell};
use std::future::{pending, ready};
use std::ops::RangeInclusive;
use std::pin::pin;
use std::rc::Rc;
use std::task::{Context, Waker};

use efekt::{Computation, Effect, Environment, Operation, effect, grade, service, untracked};
use pollster::block_on;

struct Read;
struct Write;

#[service]
trait Store {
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
struct Script {
    decisions: RefCell<Vec<bool>>,
    position: Cell<usize>,
    reads: Cell<usize>,
    writes: Cell<usize>,
}

impl Script {
    fn next(&self) -> bool {
        let position = self.position.replace(self.position.get() + 1);
        let mut decisions = self.decisions.borrow_mut();
        if position == decisions.len() {
            decisions.push(false);
        }
        decisions[position]
    }

    /// Chooses the next combination of decisions, unless this was the last one.
    fn advance(&self) -> bool {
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
struct App {
    #[provides(Store)]
    store: Script,
}

/// Runs a program with every script, and returns how many reads and writes occurred.
macro_rules! observe {
    ($program:expr) => {{
        let app = App::default();
        let mut reads = Vec::new();
        let mut writes = Vec::new();
        loop {
            let _ = block_on($program.run_with(&app));
            reads.push(app.store.reads.get());
            writes.push(app.store.writes.get());
            assert!(reads.len() < 10_000, "too many scripts");
            if !app.store.advance() {
                break (range(&reads), range(&writes));
            }
        }
    }};
}

fn range(counts: &[usize]) -> RangeInclusive<usize> {
    *counts.iter().min().unwrap()..=*counts.iter().max().unwrap()
}

#[effect]
#[requires(Store)]
#[effects(Read = exactly(1))]
async fn load() -> Result<u32, ()> {
    Ok(env.store().read().await?)
}

#[effect]
#[requires(Store)]
#[effects(Write = exactly(1))]
async fn save(value: u32) -> Result<(), ()> {
    env.store().write(value).await
}

#[effect]
#[requires(Store)]
#[effects()]
async fn decide() -> Result<bool, ()> {
    env.store().flush().await;
    Ok(env.store().decide())
}

#[test]
fn primitive_operations_count_where_they_are_awaited() {
    #[effect]
    #[requires(Store)]
    #[effects(Read = exactly(2), Write = exactly(1))]
    async fn swap() -> Result<(), ()> {
        let store = env.store();
        let operation = store.swap();
        operation.await
    }

    #[effect]
    #[requires(Store)]
    #[effects(Read = exactly(0))]
    async fn dropped() -> Result<(), ()> {
        drop(env.store().read());
        let _ = (env.store().swap(), env.store().write(1));
        let _ = async || env.store().read();
        Ok(())
    }

    assert_eq!(observe!(load()), (1..=1, 0..=0));
    assert_eq!(observe!(save(1)), (0..=0, 1..=1));
    assert_eq!(observe!(decide()), (0..=0, 0..=0));
    assert_eq!(observe!(swap()), (2..=2, 1..=1));
    assert_eq!(observe!(dropped()), (0..=0, 0..=0));
}

#[test]
fn errors_do_not_undo_an_operation_but_can_skip_the_next() {
    #[effect]
    #[requires(Store)]
    #[effects(Read = between(1, 2))]
    async fn load_pair() -> Result<(u32, u32), ()> {
        let first = load().await?;
        let second = load().await?;
        Ok((first, second))
    }

    #[effect]
    #[requires(Store)]
    #[effects(Read = exactly(2))]
    async fn attempt_both() -> Result<(), ()> {
        let _ = load().await;
        let _ = load().await;
        Ok(())
    }

    #[effect]
    #[requires(Store)]
    #[effects(Read = between(2, 4), Write = at_most(2))]
    async fn nested() -> Result<(u32, ()), ()> {
        attempt_both().await?;
        let (first, second) = load_pair().await?;
        Ok((first + second, save(save(1).await.map_or(1, |()| 2)).await?))
    }

    assert_eq!(observe!(load_pair()), (1..=2, 0..=0));
    assert_eq!(observe!(attempt_both()), (2..=2, 0..=0));
    assert_eq!(observe!(nested()), (3..=4, 0..=2));
}

#[test]
fn branches_are_joined() {
    #[effect]
    #[requires(Store)]
    #[effects(Read = at_most(1))]
    async fn maybe_load(enabled: bool) -> Result<(), ()> {
        if enabled {
            load().await?;
        }
        Ok(())
    }

    #[effect]
    #[requires(Store)]
    #[effects(Read = between(1, 3), Write = at_most(1))]
    async fn choose() -> Result<u32, ()> {
        let value = match (env.store().decide(), load().await) {
            (true, Ok(value)) if value > 0 => load().await.unwrap_or(value),
            (true, _) => return Err(()),
            (false, Ok(_)) => {
                env.store().swap().await?;
                3
            }
            (false, Err(())) => 4,
        };
        Ok(value)
    }

    #[effect]
    #[requires(Store)]
    #[effects(Read = between(1, 2), Write = at_most(1))]
    async fn short_circuit() -> Result<bool, ()> {
        let both = load().await.is_ok() && save(1).await.is_ok();
        Ok(both || load().await.is_ok())
    }

    #[effect]
    #[requires(Store)]
    #[effects(Read = between(1, 2), Write = at_most(1))]
    async fn left_early() -> Result<u32, ()> {
        let Ok(value) = load().await else {
            return Ok(0);
        };
        let value = 'found: {
            if decide().await? {
                break 'found value;
            }
            save(value).await?;
            load().await?
        };
        Ok(value)
    }

    assert_eq!(observe!(maybe_load(true)), (1..=1, 0..=0));
    assert_eq!(observe!(maybe_load(false)), (0..=0, 0..=0));
    assert_eq!(observe!(choose()), (1..=3, 0..=1));
    assert_eq!(observe!(short_circuit()), (1..=2, 0..=1));
    assert_eq!(observe!(left_early()), (1..=2, 0..=1));
}

#[test]
fn loops_have_no_limit() {
    #[effect]
    #[requires(Store)]
    #[effects(Read = at_least(1), Write = unlimited)]
    async fn load_all(ids: &[u32]) -> Result<u32, ()> {
        let mut sum = load().await?;
        'ids: for id in ids {
            let mut attempts = 0;
            while decide().await? && attempts < 2 {
                attempts += 1;
                if save(*id).await.is_err() {
                    continue 'ids;
                }
                sum += load().await?;
            }
        }
        Ok(sum)
    }

    #[effect]
    #[requires(Store)]
    #[effects(Read = exactly(1))]
    async fn quiet_loop(ids: &[u32]) -> Result<u32, ()> {
        let mut sum = 0;
        for id in ids {
            sum += u32::from(env.store().decide()) + id;
        }
        Ok(sum + load().await?)
    }

    assert_eq!(observe!(load_all(&[1, 2])), (1..=5, 0..=4));
    assert_eq!(observe!(load_all(&[])), (1..=1, 0..=0));
    assert_eq!(observe!(quiet_loop(&[])), (1..=1, 0..=0));
}

#[test]
fn macros_work_unless_they_change_the_control_flow() {
    #[effect]
    #[requires(Store)]
    #[effects(Read = between(1, 2))]
    async fn describe() -> Result<String, String> {
        let value = load().await.map_err(|()| format!("{} failed", "load"))?;
        assert!(value > 0, "{value} is not positive");
        let mut values = vec![value; 2];
        values.push(load().await.unwrap_or_default());
        println!("{values:?}");
        if !matches!(values[..], [1, ..]) {
            unreachable!("{values:?}");
        }
        Ok(format!("{values:?}"))
    }

    assert_eq!(observe!(describe()), (1..=2, 0..=0));
    let app = App::default();
    let expected = Ok("[1, 1, 1]".to_owned());
    assert_eq!(block_on(describe().run_with(&app)), expected);
}

#[test]
fn combinators_compose_grades() {
    type LoadTwice = grade!(Read = between(1, 2));
    type Copy = grade!(Read = exactly(1), Write = at_most(2));

    fn load_twice<R: HasStore>()
    -> Effect<impl Computation<R, Output = (u32, u32), Error = (), Grade = LoadTwice>> {
        load().zip(load()).check_grade()
    }

    fn copy<R: HasStore>()
    -> Effect<impl Computation<R, Output = String, Error = String, Grade = Copy>> {
        load()
            .and_then(save)
            .or_else(|()| save(0))
            .map(|()| "copied".to_owned())
            .map_err(|()| "failed".to_owned())
            .check_grade()
    }

    #[effect]
    #[requires(Store)]
    #[effects(Read = between(1, 3), Write = at_most(2))]
    async fn all() -> Result<(), String> {
        load_twice().await.map_err(|()| String::new())?;
        copy().await?;
        Ok(())
    }

    #[effect]
    #[effects()]
    async fn provided(app: &App) -> Result<u32, ()> {
        Effect::succeed(1)
            .map(|value| value + app.store.reads.get().try_into().unwrap_or(0))
            .await
    }

    assert_eq!(observe!(load_twice()), (1..=2, 0..=0));
    assert_eq!(observe!(copy()), (1..=1, 1..=2));
    assert_eq!(observe!(all()), (1..=3, 0..=2));
    let app = App::default();
    assert_eq!(block_on(provided(&app).run()), Ok(1));
}

#[test]
fn an_unknown_effect_can_be_given_a_grade_that_is_trusted() {
    type LoadOnce = grade!(Read = exactly(1));

    fn load_by_hand<R: HasStore>()
    -> Effect<impl Computation<R, Output = u32, Error = (), Grade = LoadOnce>> {
        Effect::from_env(async |env: &R| env.store().read().await).assume_grade()
    }

    #[effect]
    #[requires(Store)]
    #[effects(Read = exactly(1))]
    async fn load_and_wait() -> Result<u32, ()> {
        let value = load_by_hand().await;
        untracked(ready(())).await;
        value
    }

    assert_eq!(observe!(load_and_wait()), (1..=1, 0..=0));
}

#[test]
fn effects_that_are_passed_to_an_effect_keep_their_grade() {
    type Once = grade!(Read = exactly(1));

    #[effect(env = "env: R")]
    #[requires(Store)]
    #[effects(Read = between(1, 2))]
    async fn retry<R: Copy>(
        first: Effect<impl Computation<R, Output = u32, Error = (), Grade = Once>>,
        second: Effect<impl Computation<R, Output = u32, Error = (), Grade = Once>>,
    ) -> Result<u32, ()> {
        match env.provide_to(first).await {
            Ok(value) => Ok(value),
            Err(()) => env.provide_to(second).await,
        }
    }

    assert_eq!(observe!(retry(load(), load())), (1..=2, 0..=0));
}

#[test]
fn operations_are_values_that_functions_can_pass_on() {
    fn same<T>(value: T) -> T {
        value
    }

    fn choose<F: IntoFuture, G>(
        condition: bool,
        operations: [Operation<F, G>; 2],
    ) -> Option<Operation<F, G>> {
        operations.into_iter().nth(usize::from(condition))
    }

    #[effect]
    #[requires(Store)]
    #[effects(Read = exactly(1), Write = at_most(1))]
    async fn program() -> Result<u32, ()> {
        let store = env.store();
        let value = same(store.read()).await;
        let write = |value| store.write(value);
        if let Some(operation) = choose(value.is_ok(), [write(1), write(2)]) {
            operation.await?;
        }
        value
    }

    assert_eq!(observe!(program()), (1..=1, 1..=1));
}

#[test]
fn nothing_happens_before_an_effect_is_polled() {
    let app = App::default();
    let future = load().zip(load()).run_with(&app);
    assert_eq!(app.store.reads.get(), 0);
    drop(future);
    drop(load().provide::<_, ()>(&app));
    assert_eq!(app.store.reads.get(), 0);
    assert_eq!(block_on(load().run_with(&app)), Ok(1));
    assert_eq!(app.store.reads.get(), 1);
}

#[test]
fn a_cancelled_effect_stays_within_its_budget() {
    #[effect]
    #[requires(Store)]
    #[effects(Read = exactly(2))]
    async fn suspended() -> Result<(), ()> {
        let _ = load().await;
        untracked(pending::<()>()).await;
        let _ = load().await;
        Ok(())
    }

    let app = App::default();
    {
        let mut future = pin!(suspended().run_with(&app));
        let mut context = Context::from_waker(Waker::noop());
        assert!(future.as_mut().poll(&mut context).is_pending());
    }
    assert_eq!(app.store.reads.get(), 1);
}

#[test]
fn labels_are_types_and_not_names() {
    mod other {
        pub struct Read;
    }
    type Alias = Read;
    use Read as Renamed;

    #[service(accessor = "remote")]
    trait Remote {
        #[emits(other::Read)]
        async fn fetch(&self) -> Result<u32, ()>;
    }

    impl Remote for () {
        async fn fetch(&self) -> Result<u32, ()> {
            Ok(2)
        }
    }

    #[derive(Environment)]
    struct Both {
        #[provides(Store)]
        store: Script,
        #[provides(Remote)]
        remote: (),
    }

    #[effect]
    #[requires(Store, Remote)]
    #[effects(self::Read = exactly(2), other::Read = exactly(1))]
    async fn both() -> Result<u32, ()> {
        let aliased = aliased().await;
        let renamed = renamed().await;
        Ok(env.remote().fetch().await? + aliased? + renamed?)
    }

    #[effect]
    #[requires(Store)]
    #[effects(Alias = exactly(1))]
    async fn aliased() -> Result<u32, ()> {
        load().await
    }

    #[effect]
    #[requires(Store)]
    #[effects(Renamed = exactly(1))]
    async fn renamed() -> Result<u32, ()> {
        env.store().read().await
    }

    let app = Both {
        store: Script::default(),
        remote: (),
    };
    assert_eq!(block_on(both().run_with(&app)), Ok(4));
}

#[test]
fn separate_functions_can_use_services_with_the_same_accessor() {
    #[service(accessor = "store")]
    trait Archive {
        #[emits(Write)]
        async fn read(&self) -> Result<u32, ()>;
    }

    impl Archive for () {
        async fn read(&self) -> Result<u32, ()> {
            Ok(7)
        }
    }

    #[derive(Default, Environment)]
    struct Both {
        #[provides(Store)]
        store: Script,
        #[provides(Archive)]
        archive: (),
    }

    #[effect]
    #[requires(Store)]
    #[effects(Read = exactly(1))]
    async fn from_store() -> Result<u32, ()> {
        env.store().read().await
    }

    #[effect]
    #[requires(Archive)]
    #[effects(Write = exactly(1))]
    async fn from_archive() -> Result<u32, ()> {
        env.store().read().await
    }

    #[effect]
    #[requires(Store, Archive)]
    #[effects(Read = exactly(1), Write = exactly(1))]
    async fn from_both() -> Result<(u32, u32), ()> {
        let stored = from_store().await;
        let archived = from_archive().await;
        Ok((stored?, archived?))
    }

    let both = Both::default();
    assert_eq!(block_on(from_both().run_with(&both)), Ok((1, 7)));
}

#[test]
fn large_numbers_are_exact() {
    #[service]
    trait Bulk {
        #[emits(Read = 99_999_999_999)]
        async fn load_all(&self);
    }

    impl Bulk for () {
        async fn load_all(&self) {}
    }

    #[derive(Environment)]
    struct Archive {
        #[provides(Bulk)]
        bulk: (),
    }

    #[effect]
    #[requires(Bulk)]
    #[effects(Read = exactly(199_999_999_998))]
    async fn twice() -> Result<(), ()> {
        env.bulk().load_all().await;
        env.bulk().load_all().await;
        Ok(())
    }

    assert_eq!(block_on(twice().run_with(&Archive { bulk: () })), Ok(()));
}

#[test]
fn a_local_service_can_have_effects() {
    #[service]
    trait Counter {
        #[emits(Read)]
        async fn next(&self) -> Rc<u32>;
    }

    impl Counter for Rc<Cell<u32>> {
        async fn next(&self) -> Rc<u32> {
            self.update(|count| count + 1);
            Rc::new(self.get())
        }
    }

    #[derive(Environment)]
    struct Local {
        #[provides(Counter)]
        counter: Rc<Cell<u32>>,
    }

    #[effect]
    #[requires(Counter)]
    #[effects(Read = exactly(2))]
    async fn count() -> Result<u32, String> {
        let first = env.counter().next().await;
        let second = env.counter().next().await;
        Ok(*first + *second)
    }

    let local = Local {
        counter: Rc::default(),
    };
    assert_eq!(block_on(count().run_with(&local)), Ok(3));
}

#[test]
fn a_fragment_of_a_macro_is_evaluated_as_a_whole() {
    macro_rules! define {
        ($condition:expr) => {
            #[effect]
            #[requires(Store)]
            #[effects(Read = exactly(1))]
            async fn compare() -> Result<bool, ()> {
                Ok($condition == (env.store().read().await? == 0))
            }
        };
    }

    define!(1 == 1 || 1 == 2);

    let app = App::default();
    assert_eq!(block_on(compare().run_with(&app)), Ok(false));
    assert_eq!(app.store.reads.get(), 1);
}

#[test]
fn a_compound_assignment_can_have_effects_in_one_of_its_operands() {
    #[effect]
    #[requires(Store)]
    #[cfg_attr(all(), effects(Read = between(1, 2)))]
    #[cfg_attr(any(), effects())]
    async fn assign() -> Result<[u32; 2], ()> {
        let mut numbers = [1, 2];
        numbers[0] += env.store().read().await?;
        numbers[env.store().read().await? as usize] <<= 3;
        Ok(numbers)
    }

    assert_eq!(observe!(assign()), (1..=2, 0..=0));
    assert_eq!(block_on(assign().run_with(&App::default())), Ok([2, 16]));
}
