//! Compares the contracts of functions with loops with what the functions do.
//!
//! As in `graded.rs`, the contracts are as narrow as possible.

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::never_loop,
    clippy::nonminimal_bool,
    clippy::reversed_empty_ranges
)]

#[path = "common/script.rs"]
mod script;

use efekt::{Computation, Effect, effect, grade, service};
use script::{App, HasStore, Read, Store, Write, observe};

const RETRIES: u32 = 4;
static ATTEMPTS: usize = 3;

mod limits {
    pub const LARGE: u64 = 1_000_000;
    pub const BYTE: u8 = 255;
}

#[test]
fn a_range_of_literals_has_a_known_length() {
    macro_rules! count {
        ($($range:expr, $count:literal;)*) => {
            $({
                #[effect(env = "env")]
                #[requires(Store)]
                #[effects(Read = exactly($count))]
                async fn load_all() -> Result<(), ()> {
                    for _ in $range {
                        let _ = env.store().read().await;
                    }
                    Ok(())
                }

                let app = App::default();
                assert_eq!(pollster::block_on(load_all().run_with(&app)), Ok(()));
                assert_eq!(app.store.reads.get(), $count);
            })*
        };
    }

    count! {
        0..4, 4;
        2..6, 4;
        0..=3, 4;
        1..=4, 4;
        0..0, 0;
        3..=3, 1;
        0..1, 1;
        0_usize..4_usize, 4;
        0_u32..4_u32, 4;
        0..4_u8, 4;
        0x0a..0b1_0000, 6;
        -2..=2, 5;
        -128..=127_i8, 256;
        (0..4), 4;
        0..(2 + 3), 5;
        0..2 * (3 + 4) - 1, 13;
        7 / 2..=17 % 10, 5;
        0..RETRIES, 4;
        1..=RETRIES * 2, 8;
        RETRIES..10, 6;
        RETRIES..2, 0;
        0..ATTEMPTS, 3;
        0..ATTEMPTS as i32 - 1, 2;
        0..=limits::BYTE, 256;
        self::limits::BYTE - 5..=255, 6;
        0..u8::MAX, 255;
        0..limits::LARGE / 1000, 1000;
        [1, 2, 3], 3;
        ["only"], 1;
    }
}

#[test]
fn a_loop_without_iterations_has_no_effects() {
    #[effect]
    #[requires(Store)]
    #[effects(Read = exactly(0), Write = exactly(1))]
    async fn nothing() -> Result<(), ()> {
        for _ in 5..2 {
            env.store().read().await?;
            loop {
                env.store().read().await?;
            }
        }
        for _ in 3..=2 {
            return Ok(());
        }
        env.store().write(1).await
    }

    assert_eq!(observe!(nothing()), (0..=0, 1..=1));
}

#[test]
fn a_range_with_variables_has_an_unknown_length() {
    #[effect]
    #[requires(Store)]
    #[effects(Read = at_least(1))]
    #[expect(non_snake_case, reason = "the name of a variable proves nothing")]
    async fn load_some(NUMBER: u32) -> Result<(), ()> {
        for _ in 0..NUMBER {
            let _ = env.store().read().await;
        }
        let _ = env.store().read().await;
        Ok(())
    }

    #[effect]
    #[requires(Store)]
    #[effects(Read = unlimited)]
    async fn load_generic<const N: usize>(_: [(); N]) -> Result<(), ()> {
        for _ in 0..N {
            let _ = env.store().read().await;
        }
        Ok(())
    }

    assert_eq!(observe!(load_some(0)), (1..=1, 0..=0));
    assert_eq!(observe!(load_some(5)), (6..=6, 0..=0));
    assert_eq!(observe!(load_generic([(); 3])), (3..=3, 0..=0));
}

#[test]
fn a_constant_is_the_one_that_is_in_scope() {
    #[effect]
    #[requires(Store)]
    #[effects(Read = exactly(2), Write = exactly(9))]
    async fn shadowed() -> Result<(), ()> {
        const RETRIES: u32 = 2;
        for _ in 0..RETRIES {
            let _ = env.store().read().await;
        }
        {
            const RETRIES: u32 = 5;
            for _ in 0..RETRIES {
                let _ = env.store().write(1).await;
            }
        }
        for _ in 0..crate::RETRIES {
            let _ = env.store().write(1).await;
        }
        Ok(())
    }

    assert_eq!(observe!(shadowed()), (2..=2, 9..=9));
}

#[test]
fn an_error_can_end_a_loop_early() {
    #[effect]
    #[requires(Store)]
    #[effects(Read = between(1, 4))]
    async fn load_batch() -> Result<(), ()> {
        for _ in 0..4 {
            env.store().read().await?;
        }
        Ok(())
    }

    #[effect]
    #[requires(Store)]
    #[effects(Read = between(1, 4), Write = at_most(5))]
    async fn copy_batch() -> Result<(), ()> {
        for _ in 0..4 {
            let value = env.store().read().await?;
            env.store().write(value).await?;
        }
        env.store().write(0).await
    }

    assert_eq!(observe!(load_batch()), (1..=4, 0..=0));
    assert_eq!(observe!(copy_batch()), (1..=4, 0..=5));
}

#[test]
fn a_break_ends_a_loop() {
    #[effect]
    #[requires(Store)]
    #[effects(Read = exactly(1))]
    async fn at_once() -> Result<(), ()> {
        for _ in 0..100 {
            let _ = env.store().read().await;
            break;
        }
        Ok(())
    }

    #[effect]
    #[requires(Store)]
    #[effects(Read = between(1, 6))]
    async fn search() -> Result<bool, ()> {
        for _ in 0..6 {
            if env.store().read().await? > 0 && env.store().decide() {
                return Ok(true);
            }
        }
        Ok(false)
    }

    #[effect]
    #[requires(Store)]
    #[effects(Read = at_most(5))]
    async fn before_the_operation() -> Result<(), ()> {
        for _ in 0..5 {
            if env.store().decide() {
                break;
            }
            let _ = env.store().read().await;
        }
        Ok(())
    }

    #[effect]
    #[requires(Store)]
    #[effects(Read = between(1, 4), Write = between(1, 4))]
    async fn with_a_value() -> Result<u32, ()> {
        let value = loop {
            let _ = env.store().read().await;
            for _ in 0..3 {
                let _ = env.store().read().await;
                if env.store().decide() {
                    break;
                }
                let _ = env.store().write(1).await;
            }
            break 7;
        };
        let _ = env.store().write(value).await;
        Ok(value)
    }

    #[effect]
    #[requires(Store)]
    #[effects(Read = between(1, 6), Write = at_most(1))]
    async fn an_outer_loop() -> Result<(), ()> {
        'outer: for _ in 0..2 {
            for _ in 0..3 {
                let _ = env.store().read().await;
                if env.store().decide() {
                    let _ = env.store().write(1).await;
                    break 'outer;
                }
            }
        }
        Ok(())
    }

    #[effect]
    #[requires(Store)]
    #[effects(Read = between(1, 3), Write = between(1, 2))]
    async fn a_block() -> Result<(), ()> {
        'block: {
            for _ in 0..3 {
                let _ = env.store().read().await;
                if env.store().decide() {
                    break 'block;
                }
            }
            let _ = env.store().write(1).await;
        }
        env.store().write(2).await
    }

    assert_eq!(observe!(at_once()), (1..=1, 0..=0));
    assert_eq!(observe!(search()), (1..=6, 0..=0));
    assert_eq!(observe!(before_the_operation()), (0..=5, 0..=0));
    assert_eq!(observe!(with_a_value()), (2..=4, 1..=4));
    assert_eq!(observe!(an_outer_loop()), (1..=6, 0..=1));
    assert_eq!(observe!(a_block()), (1..=3, 1..=2));
}

#[test]
fn a_continue_begins_the_next_iteration() {
    #[effect]
    #[requires(Store)]
    #[effects(Read = at_most(5))]
    async fn skipped() -> Result<(), ()> {
        for _ in 0..5 {
            if env.store().decide() {
                continue;
            }
            let _ = env.store().read().await;
        }
        Ok(())
    }

    #[effect]
    #[requires(Store)]
    #[effects(Read = exactly(4), Write = at_most(4))]
    async fn after_an_operation() -> Result<(), ()> {
        for _ in 0..4 {
            if env.store().read().await.is_err() {
                continue;
            }
            if env.store().decide() {
                continue;
            }
            let _ = env.store().write(1).await;
        }
        Ok(())
    }

    #[effect]
    #[requires(Store)]
    #[effects(Read = between(3, 6), Write = at_most(3))]
    async fn an_outer_loop() -> Result<(), ()> {
        'outer: for _ in 0..3 {
            for _ in 0..2 {
                if env.store().read().await.is_err() {
                    continue 'outer;
                }
            }
            let _ = env.store().write(1).await;
        }
        Ok(())
    }

    #[effect]
    #[requires(Store)]
    #[effects(Read = exactly(3), Write = exactly(0))]
    async fn always() -> Result<(), ()> {
        'outer: for _ in 0..3 {
            loop {
                let _ = env.store().read().await;
                continue 'outer;
            }
        }
        Ok(())
    }

    assert_eq!(observe!(skipped()), (0..=5, 0..=0));
    assert_eq!(observe!(after_an_operation()), (4..=4, 0..=4));
    assert_eq!(observe!(an_outer_loop()), (3..=6, 0..=3));
    assert_eq!(observe!(always()), (3..=3, 0..=0));
}

#[test]
fn nested_loops_are_multiplied() {
    #[effect]
    #[requires(Store)]
    #[effects(Read = exactly(12), Write = exactly(3))]
    async fn matrix() -> Result<(), ()> {
        for row in 0..3 {
            for column in 0..4 {
                let _ = env.store().read().await.map(|value| value + row * column);
            }
            let _ = env.store().write(row).await;
        }
        Ok(())
    }

    #[effect]
    #[requires(Store)]
    #[effects(Read = exactly(24), Write = exactly(0))]
    async fn deeper() -> Result<(), ()> {
        for _ in 0..2 {
            for _ in 0..=2 {
                for _ in [1, 2, 3, 4] {
                    let _ = env.store().read().await;
                    for _ in 0..0 {
                        let _ = env.store().write(1).await;
                    }
                }
            }
        }
        Ok(())
    }

    #[effect]
    #[requires(Store)]
    #[effects(Read = unlimited)]
    async fn triangle() -> Result<(), ()> {
        for row in 0..4 {
            for _ in 0..row {
                let _ = env.store().read().await;
            }
        }
        Ok(())
    }

    let [first, second, third] = std::array::from_fn(|_| App::default());
    let counts = |app: &App| (app.store.reads.get(), app.store.writes.get());
    assert_eq!(pollster::block_on(matrix().run_with(&first)), Ok(()));
    assert_eq!(counts(&first), (12, 3));
    assert_eq!(pollster::block_on(deeper().run_with(&second)), Ok(()));
    assert_eq!(counts(&second), (24, 0));
    assert_eq!(pollster::block_on(triangle().run_with(&third)), Ok(()));
    assert_eq!(counts(&third), (6, 0));
}

#[test]
fn a_loop_without_a_known_length_can_have_a_limit() {
    #[effect]
    #[requires(Store)]
    #[effects(Read = exactly(1))]
    async fn once() -> Result<(), ()> {
        loop {
            let _ = env.store().read().await;
            break;
        }
        Ok(())
    }

    #[effect]
    #[requires(Store)]
    #[effects(Read = at_most(1))]
    async fn at_most_once() -> Result<(), ()> {
        while env.store().decide() {
            let _ = env.store().read().await;
            break;
        }
        Ok(())
    }

    #[effect]
    #[requires(Store)]
    #[effects(Read = exactly(1), Write = at_most(1))]
    async fn in_a_condition() -> Result<(), ()> {
        while env.store().read().await.is_ok() {
            return env.store().write(1).await;
        }
        Ok(())
    }

    assert_eq!(observe!(once()), (1..=1, 0..=0));
    assert_eq!(observe!(at_most_once()), (0..=1, 0..=0));
    assert_eq!(observe!(in_a_condition()), (1..=1, 0..=1));
}

#[test]
fn a_condition_of_a_loop_occurs_more_often_than_its_body() {
    #[effect]
    #[requires(Store)]
    #[effects(Read = at_least(1), Write = unlimited)]
    async fn poll(limit: usize) -> Result<(), ()> {
        let mut attempts = 0;
        while env.store().read().await? > 0 && attempts < limit {
            attempts += 1;
            let _ = env.store().write(1).await;
        }
        Ok(())
    }

    assert_eq!(observe!(poll(0)), (1..=1, 0..=0));
    assert_eq!(observe!(poll(2)), (1..=3, 0..=2));
}

#[test]
fn a_return_does_not_reach_what_follows() {
    #[effect]
    #[requires(Store)]
    #[effects(Read = exactly(1))]
    async fn in_a_branch() -> Result<u32, ()> {
        if env.store().decide() {
            let _ = env.store().read().await;
            return Ok(1);
        }
        env.store().read().await
    }

    #[effect]
    #[requires(Store)]
    #[effects(Read = exactly(1), Write = at_most(1))]
    async fn in_an_arm(choice: Option<u32>) -> Result<u32, ()> {
        let value = match choice {
            None => return env.store().read().await,
            Some(0) => env.store().read().await?,
            Some(value) => {
                let Ok(other) = env.store().read().await else {
                    return Ok(0);
                };
                value + other
            }
        };
        env.store().write(value).await?;
        Ok(value)
    }

    #[effect]
    #[requires(Store)]
    #[effects(Read = at_most(1), Write = at_most(1))]
    async fn in_a_condition() -> Result<u32, ()> {
        if env.store().decide() && env.store().read().await.is_ok() {
            env.store().write(1).await?;
            return Ok(1);
        } else if false || !true {
            let _ = env.store().read().await;
            let _ = env.store().read().await;
        }
        Err(())
    }

    assert_eq!(observe!(in_a_branch()), (1..=1, 0..=0));
    assert_eq!(observe!(in_an_arm(None)), (1..=1, 0..=0));
    assert_eq!(observe!(in_an_arm(Some(0))), (1..=1, 0..=1));
    assert_eq!(observe!(in_an_arm(Some(1))), (1..=1, 0..=1));
    assert_eq!(observe!(in_a_condition()), (0..=1, 0..=1));
}

#[test]
fn a_function_with_a_loop_composes_like_any_other() {
    #[effect]
    #[requires(Store)]
    #[effects(Read = exactly(5))]
    async fn load_batch() -> Result<u32, ()> {
        let mut loaded = 0;
        for _ in 0..5 {
            loaded += u32::from(env.store().read().await.is_ok());
        }
        Ok(loaded)
    }

    #[effect]
    #[requires(Store)]
    #[effects(Read = exactly(10))]
    async fn load_two_batches() -> Result<u32, ()> {
        Ok(load_batch().await.unwrap_or(0) + load_batch().await?)
    }

    #[effect]
    #[requires(Store)]
    #[effects(Read = exactly(40))]
    async fn load_archive() -> Result<u32, ()> {
        let mut loaded = 0;
        for _ in 0..4 {
            loaded += load_two_batches().await.unwrap_or(0);
        }
        Ok(loaded)
    }

    type Batches = grade!(Read = between(40, 45));

    fn load_everything<R: HasStore>()
    -> Effect<impl Computation<R, Output = (u32, u32), Error = (), Grade = Batches>> {
        load_archive().zip(load_batch()).check_grade()
    }

    let app = App::default();
    let result = pollster::block_on(load_two_batches().run_with(&app));
    assert_eq!((result, app.store.reads.get()), (Ok(10), 10));
    let app = App::default();
    let result = pollster::block_on(load_everything().run_with(&app));
    assert_eq!((result, app.store.reads.get()), (Ok((40, 5)), 45));
}

#[test]
fn a_large_loop_is_not_unrolled() {
    #[service]
    trait Sensor {
        #[emits(Read)]
        async fn measure(&self) -> u32;
    }

    impl Sensor for () {
        async fn measure(&self) -> u32 {
            1
        }
    }

    #[derive(efekt::Environment)]
    struct Device {
        #[provides(Sensor)]
        sensor: (),
    }

    #[effect]
    #[requires(Sensor)]
    #[effects(Read = exactly(1_000_000))]
    async fn sample() -> Result<u32, ()> {
        let mut sum = 0;
        for _ in 0..1_000 {
            for _ in 0..limits::LARGE / 1_000 {
                sum += env.sensor().measure().await;
            }
        }
        Ok(sum)
    }

    let device = Device { sensor: () };
    assert_eq!(
        pollster::block_on(sample().run_with(&device)),
        Ok(1_000_000)
    );
}
