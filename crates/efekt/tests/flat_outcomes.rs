//! Compares contracts that do not mention outcomes with the same contracts for each outcome.
//!
//! What a function does can depend on the outcome of an operation although its own contract does not.
//! Then both forms of the contract have to be accepted, and the executions prove that it is not wider
//! than necessary. The narrower contracts in `ui/graded_flat_outcomes.rs` are rejected.

use std::ops::RangeInclusive;

use efekt::effect;
use script::{HasStore, Read, Store, Write, observe};

#[path = "common/script.rs"]
mod script;

/// Reads once before an error, and four times before a success.
#[effect]
#[requires(Store)]
#[effects(on_ok(Read = exactly(4)), on_err(Read = exactly(1)))]
async fn batch() -> Result<u32, ()> {
    let value = env.store().read().await?;
    for _ in 0..3 {
        let _ = env.store().read().await;
    }
    Ok(value)
}

#[effect]
#[requires(Store)]
#[effects(Read = exactly(1))]
async fn extra() -> Result<u32, ()> {
    env.store().read().await
}

#[effect]
#[requires(Store)]
#[effects(Write = exactly(1))]
async fn save() -> Result<(), ()> {
    env.store().write(1).await
}

/// Fails or succeeds without any effect.
#[effect]
#[requires(Store)]
#[effects()]
async fn chosen() -> Result<(), ()> {
    if env.store().decide() {
        Ok(())
    } else {
        Err(())
    }
}

/// Writes only if it fails.
#[effect]
#[requires(Store)]
#[effects(on_ok(Read = exactly(4), Write = exactly(0)), on_err(Read = exactly(1), Write = exactly(1)))]
async fn reported() -> Result<u32, ()> {
    let result = batch().await;
    if result.is_err() {
        let _ = save().await;
    }
    result
}

/// Reads once if it fails.
#[effect]
#[requires(Store)]
#[effects(on_ok(), on_err(Read = exactly(1)))]
async fn attempt() -> Result<u32, ()> {
    if env.store().decide() {
        return Ok(1);
    }
    let _ = env.store().read().await;
    Err(())
}

/// Declares functions with a contract in both forms, and compares them with the executions.
macro_rules! check {
    ($contract:tt $expected:expr; $($name:ident $body:block)*) => {$(
        mod $name {
            use super::*;

            #[effect]
            #[requires(Store)]
            #[effects $contract]
            #[allow(clippy::all, clippy::pedantic, unused, reason = "unusual on purpose")]
            pub async fn flat() -> Result<u32, ()> $body

            #[effect]
            #[requires(Store)]
            #[effects(on_ok $contract, on_err $contract)]
            #[allow(clippy::all, clippy::pedantic, unused, reason = "unusual on purpose")]
            pub async fn explicit() -> Result<u32, ()> $body
        }
        let expected: (RangeInclusive<usize>, RangeInclusive<usize>) = $expected;
        assert_eq!(observe!($name::flat()), expected, stringify!($name));
        assert_eq!(observe!($name::explicit()), expected, stringify!($name));
    )*};
}

#[test]
fn a_recovery_does_not_add_to_a_success() {
    check! {
        (Read = between(2, 4)) (2..=4, 0..=0);
        by_method { let result = batch().await; if result.is_err() { let _ = extra().await; } result }
        by_the_other_method {
            let result = batch().await;
            if !result.is_ok() { let _ = extra().await; }
            result
        }
        by_alternative {
            let result = batch().await;
            if result.is_ok() { result } else { extra().await }
        }
        by_macro {
            let result = batch().await;
            if matches!(result, Err(_)) { let _ = extra().await; }
            result
        }
        by_match {
            let result = batch().await;
            match result { Ok(value) => Ok(value), Err(error) => { let _ = extra().await; Err(error) } }
        }
        by_if_let { let result = batch().await; if let Err(()) = result { let _ = extra().await; } result }
        by_if_let_else {
            let result = batch().await;
            if let Ok(value) = result { Ok(value) } else { extra().await }
        }
        by_let_else {
            let result = batch().await;
            let Ok(value) = result else { return extra().await; };
            Ok(value)
        }
        by_operator { let result = batch().await; let _ = result.is_err() && extra().await.is_ok(); result }
        converted {
            let result = batch().await;
            match result { Ok(_) => Err(()), Err(()) => { let _ = extra().await; Ok(0) } }
        }
        without_a_variable {
            match batch().await { Ok(value) => Ok(value), Err(()) => extra().await }
        }
        without_a_variable_by_if_let { if let Err(()) = batch().await { let _ = extra().await; } Ok(1) }
        forgotten { let result = batch().await; if result.is_err() { let _ = extra().await; } Ok(1) }
        failed { let result = batch().await; if result.is_err() { let _ = extra().await; } Err(()) }
    }
}

#[test]
fn a_success_can_have_consequences() {
    check! {
        (Read = between(1, 5)) (1..=5, 0..=0);
        by_method { let result = batch().await; if result.is_ok() { let _ = extra().await; } result }
        by_early_return {
            let result = batch().await;
            if result.is_err() { return result; }
            let _ = extra().await;
            result
        }
        by_question_mark { let result = batch().await; result?; extra().await }
        by_match { let result = batch().await; match result { Ok(_) => extra().await, Err(()) => result } }
        by_break {
            let result = batch().await;
            'end: { if result.is_err() { break 'end; } let _ = extra().await; }
            result
        }
    }
}

#[test]
fn a_contract_can_be_exact_for_both_outcomes() {
    check! {
        (Read = exactly(4)) (4..=4, 0..=0);
        by_method {
            let result = batch().await;
            if result.is_err() { for _ in 0..3 { let _ = extra().await; } }
            result
        }
        by_match {
            match batch().await {
                Ok(value) => Ok(value),
                Err(()) => { for _ in 0..3 { let _ = extra().await; } Err(()) }
            }
        }
    }
    check! {
        (Read = exactly(1)) (1..=1, 0..=0);
        by_an_attempt { let result = attempt().await; if result.is_ok() { let _ = extra().await; } result }
        after_a_certain_success { let first: Result<u32, ()> = Ok(1); first?; extra().await }
        after_certain_ones { Ok::<_, ()>(1)?; let other = Ok::<u32, ()>(2); other?; extra().await }
    }
    check! {
        (Read = at_most(1)) (0..=1, 0..=0);
        before_a_certain_error {
            if chosen().await.is_ok() { extra().await?; Err(())?; }
            if chosen().await.is_ok() { extra().await?; }
            Ok(1)
        }
    }
}

#[test]
fn every_effect_has_its_own_bound() {
    check! {
        (Read = between(2, 4), Write = exactly(1)) (2..=4, 1..=1);
        opposite {
            let result = reported().await;
            if result.is_err() { let _ = extra().await; } else { let _ = save().await; }
            result
        }
        in_between {
            let result = batch().await;
            let _ = save().await;
            if result.is_err() { let _ = extra().await; }
            result
        }
    }
    check! {
        (Read = between(3, 5), Write = exactly(1)) (3..=5, 1..=1);
        several_in_between {
            let result = batch().await;
            let other = extra().await;
            if result.is_err() { let _ = extra().await; }
            let _ = save().await;
            result
        }
    }
}

#[test]
fn several_results_are_open() {
    check! {
        (Read = between(3, 8)) (3..=8, 0..=0);
        two {
            let first = batch().await;
            let second = batch().await;
            if first.is_err() { let _ = extra().await; }
            first?;
            second
        }
    }
    check! {
        (Read = between(4, 8)) (4..=8, 0..=0);
        both_recover {
            let first = batch().await;
            let second = batch().await;
            if second.is_err() { let _ = extra().await; }
            if first.is_err() { let _ = extra().await; }
            second
        }
    }
    check! {
        (Read = between(2, 9)) (2..=9, 0..=0);
        both_succeed {
            let first = batch().await;
            let second = batch().await;
            if first.is_ok() && second.is_ok() { let _ = extra().await; }
            Ok(1)
        }
    }
}

#[test]
fn a_result_has_several_names() {
    check! {
        (Read = between(2, 4)) (2..=4, 0..=0);
        by_reference {
            let result = batch().await;
            let shared = &result;
            if shared.is_err() { let _ = extra().await; }
            result
        }
        by_alias {
            let result = batch().await;
            let other = result;
            if other.is_err() { let _ = extra().await; }
            result
        }
        by_the_first_name {
            let result = batch().await;
            let other = result;
            if result.is_err() { let _ = extra().await; }
            other
        }
        in_scopes {
            let result = { let inner = batch().await; inner };
            { { if result.is_err() { let result = extra().await; let _ = result; } } }
            result
        }
    }
    check! {
        (Read = between(2, 5)) (2..=5, 0..=0);
        for_another_result {
            let result = extra().await;
            let _ = result;
            let result = { let _ = result; batch().await };
            if result.is_err() { return result; }
            result
        }
    }
}

/// The result that is returned also tells something about the other one.
#[test]
fn a_returned_result_is_related_to_another_one() {
    check! {
        (Read = between(5, 8)) (5..=8, 0..=0);
        one_of_both {
            let first = batch().await;
            let second = batch().await;
            if first.is_err() && second.is_err() {
                for _ in 0..3 { let _ = extra().await; }
                return second;
            }
            first
        }
    }
}

/// Some libraries have a function with the name of a variant. Only a contract for each outcome has to
/// know what it returns.
#[test]
fn a_function_can_have_the_name_of_a_variant() {
    mod library {
        #[expect(non_snake_case, clippy::unnecessary_wraps, reason = "like the variant")]
        pub fn Ok(value: u32) -> Result<u32, ()> {
            Result::Ok(value)
        }
    }

    use library::Ok;

    #[effect]
    #[requires(Store)]
    #[effects(Read = between(2, 4))]
    async fn recover() -> Result<u32, ()> {
        let result = batch().await;
        if result.is_err() {
            return extra().await;
        }
        Ok(1)
    }

    assert_eq!(observe!(recover()), (2..=4, 0..=0));
}

#[test]
fn iterations_are_counted() {
    check! {
        (Read = between(6, 12)) (6..=12, 0..=0);
        each_one_recovers {
            for _ in 0..3 {
                let result = batch().await;
                if result.is_err() { let _ = extra().await; }
            }
            Ok(1)
        }
        each_one_recovers_in_an_arm {
            for _ in 0..3 { match batch().await { Ok(_) => {} Err(()) => { let _ = extra().await; } } }
            Ok(1)
        }
    }
}

#[test]
#[allow(non_upper_case_globals)]
fn a_lowercase_constant_can_match_part_of_a_success() {
    check! {
        (Read = at_most(5)) (1..=5, 0..=0);
        matching {
            let result = batch().await;
            if let Ok(limit) = result { let _ = extra().await; }
            result
        }
    }
    check! {
        (Read = at_most(5)) (1..=4, 0..=0);
        missing {
            let result = batch().await;
            if let Ok(missing_limit) = result { let _ = extra().await; }
            result
        }
    }
}

/// The name is a variable here, so the second result is known to be a success if it does not match.
#[test]
fn a_variable_matches_every_error() {
    check! {
        (Read = at_most(9)) (2..=9, 0..=0);
        related {
            let first = batch().await;
            let second = batch().await;
            if first.is_err() && second.is_err() { return first; }
            if let Err(error) = second { let _ = extra().await; }
            first?;
            let _ = extra().await;
            second
        }
    }
}

#[allow(non_upper_case_globals)]
const limit: u32 = 1;
#[allow(non_upper_case_globals)]
const missing_limit: u32 = 2;
