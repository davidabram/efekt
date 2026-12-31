//! Compares contracts that depend on the outcome with what the functions do.
//!
//! Each program runs once for every combination of decisions and failures. For each outcome, the
//! occurrences that this observes must be the ones in the contract, neither more nor fewer. The `ui`
//! tests check the other direction, that the compiler rejects narrower contracts.

use efekt::grade::{AndThen, Exactly, Occurs, Times};
use efekt::{Computation, Effect, effect, grade};
use observed::observe_outcomes;
use script::{HasStore, Read, Store, Write, observe};

#[path = "common/observed.rs"]
mod observed;
#[path = "common/script.rs"]
mod script;

#[effect]
#[requires(Store)]
#[effects(Read = exactly(1))]
async fn load() -> Result<u32, ()> {
    env.store().read().await
}

#[effect]
#[requires(Store)]
#[effects(Write = exactly(1))]
async fn save(value: u32) -> Result<(), ()> {
    env.store().write(value).await
}

#[effect]
#[requires(Store)]
#[effects(on_ok(Read = exactly(4)), on_err(Read = between(1, 4)))]
async fn load_batch() -> Result<u32, ()> {
    let mut sum = 0;
    for _ in 0..4 {
        sum += load().await?;
    }
    Ok(sum)
}

#[test]
fn an_error_ends_a_sequence() {
    #[effect]
    #[requires(Store)]
    #[effects(on_ok(Read = exactly(8)), on_err(Read = between(1, 8)))]
    async fn two_batches() -> Result<u32, ()> {
        let first = load_batch().await?;
        let second = load_batch().await?;
        Ok(first + second)
    }

    /// The error is converted, which does not change the outcome.
    #[effect]
    #[requires(Store)]
    #[effects(on_ok(Read = exactly(5), Write = exactly(1)), on_err(Read = between(1, 5), Write = at_most(1)))]
    async fn converted() -> Result<u32, String> {
        struct Reason;

        impl From<Reason> for String {
            fn from(_: Reason) -> Self {
                "failed".to_owned()
            }
        }

        let sum = load_batch().await.map_err(|()| Reason)?;
        save(sum).await.map_err(|()| Reason)?;
        Ok(load().await.map_err(|()| Reason)?)
    }

    assert_eq!(
        observe_outcomes!(load_batch()),
        [Some((4..=4, 0..=0)), Some((1..=4, 0..=0))]
    );
    assert_eq!(
        observe_outcomes!(two_batches()),
        [Some((8..=8, 0..=0)), Some((1..=8, 0..=0))]
    );
    assert_eq!(
        observe_outcomes!(converted()),
        [Some((5..=5, 1..=1)), Some((1..=5, 0..=1))]
    );
}

#[test]
fn a_result_is_passed_on() {
    #[effect]
    #[requires(Store)]
    #[effects(on_ok(Read = exactly(4)), on_err(Read = between(1, 4)))]
    async fn last() -> Result<u32, ()> {
        load_batch().await
    }

    #[effect]
    #[requires(Store)]
    #[effects(on_ok(Read = exactly(4)), on_err(Read = between(1, 4)))]
    #[allow(clippy::needless_return)]
    async fn returned(nested: bool) -> Result<u32, ()> {
        if nested {
            return { load_batch().await };
        }
        return load_batch().await;
    }

    #[effect]
    #[requires(Store)]
    #[effects(on_ok(Read = exactly(4)), on_err(Read = between(1, 4)))]
    #[allow(clippy::needless_match)]
    async fn matched() -> Result<u32, ()> {
        match load_batch().await {
            Ok(value) => Ok(value),
            Err(error) => Err(error),
        }
    }

    #[effect]
    #[requires(Store)]
    #[effects(on_ok(Read = exactly(4)), on_err(Read = between(1, 4)))]
    async fn mapped() -> Result<String, String> {
        let describe = |value: u32| value.to_string();
        load_batch()
            .await
            .map(describe)
            .map_err(|()| "failed".to_owned())
    }

    let expected = [Some((4..=4, 0..=0)), Some((1..=4, 0..=0))];
    assert_eq!(observe_outcomes!(last()), expected);
    assert_eq!(observe_outcomes!(returned(true)), expected);
    assert_eq!(observe_outcomes!(returned(false)), expected);
    assert_eq!(observe_outcomes!(matched()), expected);
    assert_eq!(observe_outcomes!(mapped()), expected);
}

#[test]
fn a_match_tells_the_outcomes_apart() {
    #[effect]
    #[requires(Store)]
    #[effects(on_ok(Read = exactly(1)), on_err(Read = exactly(1), Write = exactly(1)))]
    async fn records_the_error() -> Result<u32, ()> {
        match load().await {
            Ok(value) => Ok(value),
            Err(error) => {
                let _ = save(0).await;
                Err(error)
            }
        }
    }

    /// An error becomes a success, and a success becomes an error.
    #[effect]
    #[requires(Store)]
    #[effects(on_ok(Read = between(1, 4), Write = exactly(1)), on_err(Read = exactly(4)))]
    async fn inverted() -> Result<(), u32> {
        if let Ok(value) = load_batch().await {
            return Err(value);
        }
        let _ = save(1).await;
        Ok(())
    }

    #[effect]
    #[requires(Store)]
    #[effects(on_ok(Read = exactly(5)), on_err(Read = between(1, 5)))]
    async fn left_early() -> Result<u32, ()> {
        let Ok(first) = load_batch().await else {
            return Err(());
        };
        match load().await {
            Ok(second) if second > first => Ok(second),
            Ok(_) => Ok(first),
            Err(()) => Err(()),
        }
    }

    #[effect]
    #[requires(Store)]
    #[effects(on_ok(Read = exactly(1), Write = at_most(1)), on_err(Read = exactly(1), Write = at_most(1)))]
    async fn nested() -> Result<u32, ()> {
        match load().await {
            Ok(value) => match save(value).await {
                Ok(()) => Ok(value),
                Err(()) => Err(()),
            },
            _ => Err(()),
        }
    }

    assert_eq!(
        observe_outcomes!(records_the_error()),
        [Some((1..=1, 0..=0)), Some((1..=1, 1..=1))]
    );
    assert_eq!(
        observe_outcomes!(inverted()),
        [Some((1..=4, 1..=1)), Some((4..=4, 0..=0))]
    );
    assert_eq!(
        observe_outcomes!(left_early()),
        [Some((5..=5, 0..=0)), Some((1..=5, 0..=0))]
    );
    assert_eq!(
        observe_outcomes!(nested()),
        [Some((1..=1, 1..=1)), Some((1..=1, 0..=1))]
    );
}

#[test]
fn loops_end_early_with_an_error() {
    #[effect]
    #[requires(Store)]
    #[effects(
        on_ok(Read = exactly(5), Write = exactly(5)),
        on_err(Read = between(1, 5), Write = at_most(5)),
    )]
    async fn copy_five() -> Result<(), ()> {
        for _ in 1..=5 {
            let value = load().await?;
            save(value).await?;
        }
        Ok(())
    }

    #[effect]
    #[requires(Store)]
    #[effects(on_ok(Read = exactly(6)), on_err(Read = between(1, 6)))]
    async fn nested() -> Result<(), ()> {
        for _ in 0..2 {
            for _ in [1, 2, 3] {
                load().await?;
            }
        }
        Ok(())
    }

    /// Ends with the first value that it finds.
    #[effect]
    #[requires(Store)]
    #[effects(on_ok(Read = between(1, 3)), on_err(Read = exactly(3)))]
    async fn first_success() -> Result<u32, ()> {
        for _ in 0..3 {
            if let Ok(value) = load().await {
                return Ok(value);
            }
        }
        Err(())
    }

    #[effect]
    #[requires(Store)]
    #[effects(Read = exactly(0), on_ok(Write = exactly(1)), on_err(Write = exactly(1)))]
    async fn empty() -> Result<(), ()> {
        for _ in 0..0 {
            load().await?;
        }
        save(1).await
    }

    /// Nobody knows how often this loop runs, but an error needs at least one read.
    #[effect]
    #[requires(Store)]
    #[effects(on_ok(Read = unlimited), on_err(Read = at_least(1)))]
    async fn unknown(count: u32) -> Result<(), ()> {
        for _ in 0..count {
            load().await?;
        }
        Ok(())
    }

    assert_eq!(
        observe_outcomes!(copy_five()),
        [Some((5..=5, 5..=5)), Some((1..=5, 0..=5))]
    );
    assert_eq!(
        observe_outcomes!(nested()),
        [Some((6..=6, 0..=0)), Some((1..=6, 0..=0))]
    );
    assert_eq!(
        observe_outcomes!(first_success()),
        [Some((1..=3, 0..=0)), Some((3..=3, 0..=0))]
    );
    assert_eq!(
        observe_outcomes!(empty()),
        [Some((0..=0, 1..=1)), Some((0..=0, 1..=1))]
    );
    assert_eq!(
        observe_outcomes!(unknown(3)),
        [Some((3..=3, 0..=0)), Some((1..=3, 0..=0))]
    );
    assert_eq!(observe_outcomes!(unknown(0)), [Some((0..=0, 0..=0)), None]);
}

/// Such a type is written by hand. Its first bound does not depend on the outcome, but the rest does.
#[test]
fn a_grade_can_end_with_one_that_depends_on_the_outcome() {
    type LoadOnce = grade!(Read = exactly(1));
    type SaveAndLoad = (
        Occurs<Write, Exactly<Times<1>>>,
        AndThen<LoadOnce, LoadOnce>,
    );

    fn save_and_load<R: HasStore>()
    -> Effect<impl Computation<R, Output = u32, Error = (), Grade = SaveAndLoad>> {
        Effect::from_env(async |env: &R| {
            let _ = env.store().write(1).await;
            env.store().read().await?;
            env.store().read().await
        })
        .assume_grade()
    }

    #[effect]
    #[requires(Store)]
    #[effects(Write = exactly(1), on_ok(Read = exactly(2)), on_err(Read = between(1, 2)))]
    async fn pass_on() -> Result<u32, ()> {
        save_and_load().await
    }

    assert_eq!(
        observe_outcomes!(pass_on()),
        [Some((2..=2, 1..=1)), Some((1..=2, 1..=1))]
    );
}

#[test]
fn combinators_know_the_outcome() {
    type Both = grade!(on_ok(Read = exactly(5)), on_err(Read = between(1, 5)));
    type Either = grade!(on_ok(Read = between(1, 5)), on_err(Read = between(2, 5)));
    type Copy = grade!(
        on_ok(Read = exactly(1), Write = between(1, 2)),
        on_err(Read = exactly(1), Write = at_most(2)),
    );

    fn both<R: HasStore>()
    -> Effect<impl Computation<R, Output = (u32, u32), Error = (), Grade = Both>> {
        load_batch().zip(load()).check_grade()
    }

    fn either<R: HasStore>() -> Effect<impl Computation<R, Output = u32, Error = (), Grade = Either>>
    {
        load().or_else(|()| load_batch()).check_grade()
    }

    fn copy<R: HasStore>() -> Effect<impl Computation<R, Output = (), Error = (), Grade = Copy>> {
        load()
            .map(|value| value + 1)
            .and_then(|value| save(value).or_else(move |()| save(value)))
            .check_grade()
    }

    #[effect]
    #[requires(Store)]
    #[effects(on_ok(Read = between(6, 10)), on_err(Read = between(1, 10)))]
    async fn all() -> Result<u32, ()> {
        let (first, second) = both().await?;
        Ok(first + second + either().await?)
    }

    assert_eq!(
        observe_outcomes!(both()),
        [Some((5..=5, 0..=0)), Some((1..=5, 0..=0))]
    );
    assert_eq!(
        observe_outcomes!(either()),
        [Some((1..=5, 0..=0)), Some((2..=5, 0..=0))]
    );
    assert_eq!(
        observe_outcomes!(copy()),
        [Some((1..=1, 1..=2)), Some((1..=1, 0..=2))]
    );
    assert_eq!(
        observe_outcomes!(all()),
        [Some((6..=10, 0..=0)), Some((1..=10, 0..=0))]
    );
}

#[test]
fn a_contract_can_be_weaker_than_the_grade() {
    #[effect]
    #[requires(Store)]
    #[effects(Read = between(1, 4))]
    async fn forgets_the_outcome() -> Result<u32, ()> {
        load_batch().await
    }

    type Flat = grade!(Read = at_most(4));
    type Wider = grade!(on_ok(Read = at_least(2)), on_err(Read = at_most(9)));

    fn flat<R: HasStore>() -> Effect<impl Computation<R, Output = u32, Error = (), Grade = Flat>> {
        load_batch().check_grade()
    }

    fn wider<R: HasStore>() -> Effect<impl Computation<R, Output = u32, Error = (), Grade = Wider>>
    {
        load_batch().check_grade()
    }

    /// A flat grade is the same for both outcomes.
    #[effect]
    #[requires(Store)]
    #[effects(on_ok(Read = exactly(1)), on_err(Read = exactly(1)))]
    async fn from_flat() -> Result<u32, ()> {
        load().await
    }

    let batch = [Some((4..=4, 0..=0)), Some((1..=4, 0..=0))];
    assert_eq!(observe_outcomes!(forgets_the_outcome()), batch);
    assert_eq!(observe_outcomes!(flat()), batch);
    assert_eq!(observe!(flat()), (1..=4, 0..=0));
    assert_eq!(observe_outcomes!(wider()), batch);
    assert_eq!(
        observe_outcomes!(from_flat()),
        [Some((1..=1, 0..=0)), Some((1..=1, 0..=0))]
    );
}
