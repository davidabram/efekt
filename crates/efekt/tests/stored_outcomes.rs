//! Compares contracts with what functions do that store results in variables.
//!
//! As in `outcomes.rs`, each contract must be exactly what the executions show. So a function that
//! compiles proves that the compiler knows as much as someone who has seen every execution, and the
//! assertion proves that the contract is not wider than it has to be.

use efekt::{Computation, Effect, effect, grade};
use observed::observe_outcomes;
use script::{HasStore, Read, Store, Write, observe};

#[path = "common/observed.rs"]
mod observed;
#[path = "common/script.rs"]
mod script;

#[effect]
#[requires(Store)]
#[effects(on_ok(Read = exactly(4)), on_err(Read = between(1, 4)))]
async fn batch() -> Result<u32, ()> {
    let mut sum = 0;
    for _ in 0..4 {
        sum += env.store().read().await?;
    }
    Ok(sum)
}

#[effect]
#[requires(Store)]
#[effects(Read = exactly(1))]
async fn extra_read() -> Result<u32, ()> {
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
#[effects()]
async fn chosen() -> Result<bool, ()> {
    Ok(env.store().decide())
}

#[effect]
#[effects()]
async fn logged() -> Result<(), ()> {
    Ok(())
}

type Expected = [Option<observed::Counts>; 2];

/// What a function does that forwards the result of `batch`.
const FORWARDED: Expected = [Some((4..=4, 0..=0)), Some((1..=4, 0..=0))];

/// Declares functions with the same contract, and compares each of them with the executions.
macro_rules! check {
    ($contract:tt $expected:expr; $($(#[$attribute:meta])* $name:ident $body:block)*) => {$(
        #[effect]
        #[requires(Store)]
        #[effects $contract]
        #[allow(
            clippy::all, clippy::pedantic, unreachable_code, unused_braces, unused_parens,
            reason = "unusual on purpose"
        )]
        $(#[$attribute])*
        async fn $name() -> Result<u32, ()> $body
        assert_eq!(observe_outcomes!($name()), $expected, stringify!($name));
    )*};
}

#[test]
fn a_stored_result_is_forwarded() {
    check! {
        (on_ok(Read = exactly(4)), on_err(Read = between(1, 4))) FORWARDED;
        last { let result = batch().await; result }
        returned { let result = batch().await; return result; }
        in_a_block { let result = batch().await; { ({ result }) } }
        with_a_type { let result: Result<u32, ()> = batch().await; result }
        in_parentheses { let result = (batch().await); (result) }
        unwrapped { let result = batch().await; Ok(result?) }
        in_steps { let result = batch().await; let value = result?; Ok(value) }
        by_a_block { let result = { batch().await }; result }
        by_a_method { let result = batch().await.map(|sum| sum + 1); result }
        by_branches { let result = if true { batch().await } else { batch().await }; result }
        renamed { let r#match = batch().await; r#match }
    }
}

#[test]
fn an_argument_can_depend_on_a_stored_result() {
    check! {
        (on_ok(Read = exactly(4), Write = exactly(1)), on_err(Read = between(1, 4), Write = at_most(1)))
        [Some((4..=4, 1..=1)), Some((1..=4, 0..=1))];
        processed { let result = batch().await; let value = result?; save(value).await?; Ok(value) }
        passed { let result = batch().await; save(result?).await?; Ok(1) }
        conditional { let result = batch().await; if result.is_ok() { save(1).await?; } result }
    }
}

#[test]
fn a_stored_result_is_matched() {
    check! {
        (on_ok(Read = exactly(4)), on_err(Read = between(1, 4))) FORWARDED;
        by_match { let result = batch().await; match result { Ok(value) => Ok(value), Err(()) => Err(()) } }
        by_reference {
            let result = batch().await;
            match &result { Ok(value) => Ok(*value), &Err(error) => Err(error) }
        }
        by_wildcard { let result = batch().await; match result { Ok(value) => Ok(value), _ => Err(()) } }
        with_a_name { let result = batch().await; match result { failed @ Err(_) => failed, other => other } }
        with_a_name_for_everything {
            let result = batch().await;
            match result { other => { if other.is_err() { return other; } Ok(other?) } }
        }
        with_a_guard {
            let result = batch().await;
            match result { Ok(value) if value > 4 => Ok(value), Ok(_) => Ok(4), Err(()) => Err(()) }
        }
        with_paths {
            let result = batch().await;
            match result { Result::Ok(value) => Ok(value), core::result::Result::Err(()) => Err(()) }
        }
        by_if_let_ok { let result = batch().await; if let Ok(value) = result { Ok(value) } else { Err(()) } }
        by_if_let_error { let result = batch().await; if let Err(()) = result { return Err(()); } Ok(1) }
        by_if_let_reference { let result = batch().await; if let Err(()) = &result { return result; } Ok(1) }
        by_let_else { let result = batch().await; let Ok(value) = result else { return result; }; Ok(value) }
        by_two_matches {
            let result = batch().await;
            match result { Ok(_) => match result { Ok(value) => Ok(value), Err(()) => Ok(0) }, Err(()) => Err(()) }
        }
    }
    check! {
        (on_ok(Read = between(1, 4)), on_err(Read = exactly(4)))
        [Some((1..=4, 0..=0)), Some((4..=4, 0..=0))];
        inverted { let result = batch().await; match result { Ok(_) => Err(()), Err(()) => Ok(0) } }
    }
}

/// The compiler can check such a variable only in a statement after the one that introduces it.
#[test]
fn a_name_from_a_pattern_is_inspected_in_the_same_statement() {
    check! {
        (Read = between(1, 4)) FORWARDED;
        by_a_match { let result = batch().await; match result { other => match other { Ok(_) => other, Err(()) => Err(()) } } }
        by_a_method { let result = batch().await; match result { other => other.map(|sum| sum + 1) } }
    }
    check! {
        (on_ok(Read = between(1, 4)), on_err(Read = between(1, 4))) FORWARDED;
        by_a_condition { let result = batch().await; if let other = result && other.is_ok() { return other; } Err(()) }
        by_a_match_with_outcomes { let result = batch().await; match result { other => match other { Ok(_) => other, Err(()) => Err(()) } } }
        by_a_method_with_outcomes { let result = batch().await; match result { other => other.map(|sum| sum + 1) } }
        by_a_macro { let result = batch().await; if let other = result && matches!(other, Ok(_)) { return other; } Err(()) }
    }
}

#[test]
fn operations_can_follow_before_a_result_is_inspected() {
    check! {
        (on_ok(Read = exactly(4)), on_err(Read = between(1, 4))) FORWARDED;
        without_effects { let result = batch().await; let _ = logged().await; result }
    }
    check! {
        (on_ok(Read = exactly(4), Write = exactly(1)), on_err(Read = between(1, 4), Write = exactly(1)))
        [Some((4..=4, 1..=1)), Some((1..=4, 1..=1))];
        with_another_effect { let result = batch().await; let _ = save(1).await; result }
    }
    check! {
        (on_ok(Read = exactly(5)), on_err(Read = between(2, 5)))
        [Some((5..=5, 0..=0)), Some((2..=5, 0..=0))];
        with_the_same_effect { let result = batch().await; let _ = extra_read().await; result }
        that_can_fail { let result = batch().await; extra_read().await?; result }
    }
    check! {
        (on_ok(Read = exactly(6)), on_err(Read = between(2, 6)))
        [Some((6..=6, 0..=0)), Some((2..=6, 0..=0))];
        that_can_fail_first {
            let result = batch().await;
            extra_read().await?;
            let _ = extra_read().await;
            result
        }
    }
    check! {
        (on_ok(Read = between(4, 5)), on_err(Read = between(1, 5)))
        [Some((4..=5, 0..=0)), Some((1..=5, 0..=0))];
        in_a_branch {
            let result = batch().await;
            if chosen().await == Ok(true) { let _ = extra_read().await; }
            result
        }
    }
}

#[test]
fn several_results_are_pending() {
    let both = [Some((8..=8, 0..=0)), Some((2..=8, 0..=0))];
    check! {
        (on_ok(Read = exactly(8)), on_err(Read = between(2, 8))) both;
        in_order {
            let first = batch().await;
            let second = batch().await;
            first?;
            second?;
            Ok(1)
        }
        in_reverse {
            let first = batch().await;
            let second = batch().await;
            second?;
            first
        }
    }
    check! {
        (on_ok(Read = exactly(8)), on_err(Read = between(1, 8)))
        [Some((8..=8, 0..=0)), Some((1..=8, 0..=0))];
        one_after_the_other {
            let first = batch().await;
            first?;
            let second = batch().await;
            second
        }
    }
    check! {
        (on_ok(Read = between(5, 8)), on_err(Read = between(2, 8)))
        [Some((5..=8, 0..=0)), Some((2..=8, 0..=0))];
        the_second_is_ignored { let first = batch().await; let _second = batch().await; first }
        the_first_is_ignored { let _first = batch().await; let second = batch().await; second }
    }
    check! {
        (on_ok(Read = exactly(12)), on_err(Read = between(3, 12)))
        [Some((12..=12, 0..=0)), Some((3..=12, 0..=0))];
        three {
            let first = batch().await;
            let second = batch().await;
            let third = batch().await;
            second?;
            third?;
            first
        }
    }
    check! {
        (on_ok(Read = exactly(4), Write = exactly(1)), on_err(Read = between(1, 4), Write = exactly(1)))
        [Some((4..=4, 1..=1)), Some((1..=4, 1..=1))];
        with_different_effects {
            let first = batch().await;
            let second = save(1).await;
            second?;
            first
        }
    }
}

/// A contract without outcomes can rely on them within the function, as for `batch().await?`.
#[test]
fn a_contract_for_both_outcomes_is_exact() {
    #[effect]
    #[requires(Store)]
    #[effects(Read = between(1, 5), Write = at_most(1))]
    async fn compensated() -> Result<u32, ()> {
        let result = batch().await;
        let Ok(value) = result else {
            return Err(());
        };
        let saved = save(value).await;
        saved?;
        extra_read().await
    }

    assert_eq!(observe!(compensated()), (1..=5, 0..=1));
}

#[test]
fn a_moved_or_copied_result_has_one_outcome() {
    check! {
        (on_ok(Read = exactly(4)), on_err(Read = between(1, 4))) FORWARDED;
        moved { let result = batch().await; let moved = result; let again = (moved); again }
        copied { let result = batch().await; let copy = result; copy?; result?; copy }
        moved_out_of_a_scope { let result = { let inner = batch().await; inner }; result }
        borrowed { let result = batch().await; let borrowed = &result; *borrowed }
        borrowed_operation { let result = &batch().await; *result }
        chosen_by_the_outcome {
            let result = batch().await;
            let other = match result { Ok(value) => Ok(value + 1), Err(()) => Err(()) };
            other
        }
        inspected_often {
            let result = batch().await;
            let copy = result;
            if result.is_err() { copy?; }
            if copy.is_ok() { return result; }
            let Err(()) = copy else { return Ok(2); };
            result
        }
    }
    check! {
        (on_ok(Read = between(1, 4), Write = exactly(1)), on_err(Read = exactly(4)))
        [Some((1..=4, 1..=1)), Some((4..=4, 0..=0))];
        inverted {
            let result = batch().await;
            let inverted = match result { Ok(_) => Err(()), Err(()) => Ok(1) };
            if inverted.is_ok() { let _ = save(1).await; }
            inverted
        }
    }
}

/// Every value of the variable has the same outcome, although the values come from several places.
#[test]
fn a_stored_result_has_a_known_outcome() {
    check! {
        (on_ok(Read = exactly(4)), on_err(Read = between(1, 4))) FORWARDED;
        by_branches_without_operations {
            let first = if chosen().await == Ok(true) { Ok(1) } else { Ok(2) };
            if first.is_err() { let _ = extra_read().await; }
            let result = batch().await;
            let value = first?;
            result.map(|sum| sum + value)
        }
    }
}

/// The outcome decides about effects on one of the ways, and stays unknown on all of them.
#[test]
fn an_inspection_can_be_in_a_branch() {
    check! {
        (on_ok(Read = exactly(4)), on_err(Read = between(1, 4), Write = at_most(1)))
        [Some((4..=4, 0..=0)), Some((1..=4, 0..=1))];
        on_one_way {
            let result = batch().await;
            if chosen().await == Ok(true) { if result.is_err() { let _ = save(1).await; } }
            result
        }
        in_an_arm {
            let result = batch().await;
            match chosen().await == Ok(true) { true => if let Err(()) = result { let _ = save(1).await; }, false => {} }
            result
        }
    }
    check! {
        (on_ok(Read = exactly(4)), on_err(Read = between(1, 4), Write = between(1, 2)))
        [Some((4..=4, 0..=0)), Some((1..=4, 1..=2))];
        before_another_one {
            let result = batch().await;
            if chosen().await == Ok(true) { if result.is_err() { let _ = save(1).await; } }
            if result.is_err() { let _ = save(1).await; }
            result
        }
        on_both_ways {
            let result = batch().await;
            if chosen().await == Ok(true) {
                if result.is_err() { let _ = save(1).await; let _ = save(1).await; }
            } else if result.is_err() {
                let _ = save(1).await;
            }
            result
        }
    }
}

/// Each effect has its own bounds, and only the last ones depend on the outcome.
#[test]
fn the_bounds_of_a_stored_result_can_be_in_any_order() {
    #[effect]
    #[requires(Store)]
    #[effects(Write = exactly(1), on_ok(Read = exactly(4)), on_err(Read = between(1, 4)))]
    async fn written_first() -> Result<u32, ()> {
        let _ = save(1).await;
        batch().await
    }

    check! {
        (on_ok(Read = exactly(4), Write = exactly(1)), on_err(Read = between(1, 4), Write = exactly(1)))
        [Some((4..=4, 1..=1)), Some((1..=4, 1..=1))];
        stored { let result = written_first().await; result }
        inspected { let result = written_first().await; if result.is_err() { return Err(()); } result }
        direct { written_first().await }
    }
}

/// The outcome of one result decides that of another one, so whoever knows one knows both.
#[test]
fn results_that_depend_on_each_other_have_one_outcome() {
    check! {
        (on_ok(Read = exactly(4), Write = exactly(1)), on_err(Read = between(1, 4)))
        [Some((4..=4, 1..=1)), Some((1..=4, 0..=0))];
        both_are_used {
            let result = batch().await;
            let other: Result<u8, u8> = match result { Ok(_) => Ok(1), Err(()) => Err(1) };
            if result.is_ok() { let _ = save(1).await; }
            if other.is_err() { return Err(()); }
            result
        }
        the_opposite {
            let result = batch().await;
            let other: Result<u8, u8> = if result.is_ok() { Err(1) } else { Ok(1) };
            if other.is_err() { let _ = save(1).await; }
            result
        }
        with_an_effect {
            let result = batch().await;
            let other: Result<u8, u8> = if result.is_ok() { let _ = save(1).await; Ok(1) } else { Err(1) };
            result?;
            if other.is_err() { return Ok(1); }
            result
        }
    }
    check! {
        (on_ok(Read = between(1, 4)), on_err(Read = exactly(4)))
        [Some((1..=4, 0..=0)), Some((4..=4, 0..=0))];
        an_outcome_with_more_reasons {
            let result = batch().await;
            let other = match result { Ok(0) => Ok(2), Ok(_) => Err(()), Err(()) => Ok(1) };
            let _ = result;
            other
        }
        in_a_branch {
            let result = batch().await;
            if chosen().await == Ok(true) {
                let other = match result { Ok(0) => Ok(2), Ok(_) => Err(()), Err(()) => Ok(1) };
                return other;
            }
            if result.is_ok() { Err(()) } else { Ok(1) }
        }
    }
}

/// An operation follows only if another one has succeeded, or if it has failed.
#[test]
fn an_operation_depends_on_the_outcome_of_another_one() {
    check! {
        (on_ok(Read = exactly(4), Write = exactly(1)), on_err(Read = between(1, 4), Write = at_most(1)))
        [Some((4..=4, 1..=1)), Some((1..=4, 0..=1))];
        written_after_a_success {
            let read = batch().await;
            let written = if read.is_ok() { save(1).await } else { Ok(()) };
            written?;
            read
        }
        inspected_in_the_other_order {
            let read = batch().await;
            let written = if let Ok(sum) = read { save(sum).await } else { Ok(()) };
            let sum = read?;
            written?;
            Ok(sum)
        }
    }
    check! {
        (on_ok(Read = exactly(4)), on_err(Read = between(2, 8)))
        [Some((4..=4, 0..=0)), Some((2..=8, 0..=0))];
        read_again_after_an_error {
            let first = batch().await;
            let second = if first.is_ok() { Ok(1) } else { batch().await };
            second?;
            first
        }
    }
    check! {
        (on_ok(Read = between(1, 4), Write = between(1, 2)), on_err(Read = between(1, 4), Write = between(1, 2)))
        [Some((1..=4, 1..=2)), Some((1..=4, 1..=2))];
        with_an_effect_for_a_part_of_the_outcomes {
            let flag = chosen().await == Ok(true);
            let first = if flag { save(1).await } else { Ok(()) };
            let read = batch().await;
            if read.is_err() {
                match first { Ok(()) => { let _ = save(1).await; } Err(()) => {} }
            } else {
                let _ = save(1).await;
            }
            if chosen().await == Ok(true) { Ok(1) } else { Err(()) }
        }
    }
}

const fn ignore(_: u32) {}

/// Neither result decides the other one, but a condition is about both.
#[test]
fn a_condition_can_be_about_several_results() {
    check! {
        (on_ok(Read = exactly(8)), on_err(Read = between(2, 8)))
        [Some((8..=8, 0..=0)), Some((2..=8, 0..=0))];
        both { let first = batch().await; let second = batch().await; if first.is_ok() && second.is_ok() { return first; } second?; first }
        either { let first = batch().await; let second = batch().await; if first.is_err() || second.is_err() { return Err(()); } first }
        a_part_of_an_outcome {
            let first = batch().await;
            let second = batch().await;
            if first.is_ok() && matches!(second, Ok(0..=2)) {}
            second?;
            first
        }
    }
    check! {
        (on_ok(Read = at_most(9)), on_err(Read = between(3, 9))) [None, Some((3..=9, 0..=0))];
        #[allow(unreachable_code)]
        after_something_that_never_continues {
            let first = batch().await;
            let second = batch().await;
            if Err::<u32, ()>(ignore(match second { Ok(_) => second?, Err(()) => extra_read().await? }))? > 0 && second.is_ok() { second? } else { second? };
            first
        }
    }
}

#[test]
fn a_name_refers_to_the_innermost_variable() {
    check! {
        (on_ok(Read = between(5, 8)), on_err(Read = between(2, 8)))
        [Some((5..=8, 0..=0)), Some((2..=8, 0..=0))];
        the_second { let result = batch().await; let _ = result; let result = batch().await; result }
        the_first { let result = batch().await; { let result = batch().await; let _ = result; } result }
        the_moved_one {
            let result = batch().await;
            let first = result;
            let result = batch().await;
            let _ = result;
            first
        }
    }
    check! {
        (on_ok(Read = exactly(4)), on_err(Read = between(1, 4))) FORWARDED;
        by_a_pattern {
            let result = batch().await;
            if let Ok(result) = result { let _ = result; }
            result
        }
        by_an_arm {
            let result = batch().await;
            match Some(1) { Some(result) if result > 0 => {} _ => {} }
            result
        }
        by_a_loop { let result = batch().await; for result in 0..2 { let _ = result; } result }
        by_a_closure { let result = batch().await; let next = |result: u32| result + 1; result.map(next) }
        by_an_item { let result = batch().await; { fn result() {} result(); } result }
        by_itself { let result = batch().await; let result = result; let result = { result }; result }
    }
}

#[test]
fn a_changed_variable_has_no_known_outcome() {
    let twice = [Some((4..=4, 0..=0)), Some((1..=4, 0..=0))];
    check! {
        (Read = between(1, 4)) twice;
        #[allow(unused_mut)]
        mutable { let mut result = batch().await; result }
    }
    check! {
        (Read = between(2, 8)) [Some((2..=8, 0..=0)), Some((2..=8, 0..=0))];
        #[allow(unused_assignments)]
        assigned {
            let mut result = batch().await;
            let other = batch().await;
            result = if chosen().await == Ok(true) { Ok(1) } else { other };
            if other.is_ok() { result } else { result.map_err(|()| ()).or(Ok(1)).and(other).or(result) }
        }
    }
    check! {
        (Read = between(1, 4)) [Some((1..=4, 0..=0)), Some((4..=4, 0..=0))];
        borrowed {
            let mut result = batch().await;
            let place = &mut result;
            *place = if place.is_ok() { Err(()) } else { Ok(1) };
            result
        }
        replaced {
            let mut result = batch().await;
            let old = std::mem::replace(&mut result, Ok(1));
            if old.is_ok() { result = Err(()); }
            result
        }
        swapped {
            let mut result = batch().await;
            let mut other = if result.is_ok() { Err(()) } else { Ok(1) };
            std::mem::swap(&mut result, &mut other);
            result
        }
        by_a_pattern {
            let mut result = batch().await;
            (result, _) = (if result.is_ok() { Err(()) } else { Ok(1) }, 0);
            result
        }
        by_a_closure {
            let mut result = batch().await;
            let mut change = || result = if result.is_ok() { Err(()) } else { Ok(1) };
            change();
            result
        }
        by_a_match {
            let mut result = batch().await;
            match &mut result { place @ Ok(_) => *place = Err(()), place => *place = Ok(1) }
            result
        }
    }
}

#[test]
fn a_method_can_keep_the_outcome() {
    check! {
        (on_ok(Read = exactly(4)), on_err(Read = between(1, 4))) FORWARDED;
        mapped { let result = batch().await; result.map(|sum| sum + 1) }
        mapped_error { let result = batch().await; let mapped = result.map_err(|()| 1); mapped.map_err(drop) }
        inspected {
            let result = batch().await;
            let result = result.inspect(|_| {}).inspect_err(|()| {});
            Ok(result?)
        }
        by_reference {
            let result = batch().await;
            match result.as_ref() { Ok(value) => Ok(*value), Err(()) => Err(()) }
        }
        mapped_reference { let result = batch().await; let next = result.as_ref().map(|sum| sum + 1); next.map_err(|()| ()) }
    }
    check! {
        (Read = between(1, 4)) FORWARDED;
        without_a_known_outcome { let result = batch().await; result.and_then(|sum| Ok(sum + 1)) }
        by_an_option { let result = batch().await; result.ok().ok_or(()) }
    }
}

#[test]
fn a_condition_tells_the_outcome() {
    check! {
        (on_ok(Read = exactly(4), Write = exactly(1)), on_err(Read = between(1, 4)))
        [Some((4..=4, 1..=1)), Some((1..=4, 0..=0))];
        is_ok { let result = batch().await; if result.is_ok() { let _ = save(1).await; } result }
        is_not_ok { let result = batch().await; if !result.is_ok() { return result; } let _ = save(1).await; Ok(1) }
        is_err { let result = batch().await; if result.is_err() { return Err(()); } let _ = save(1).await; result }
        of_a_reference {
            let result = batch().await;
            let borrowed = &result;
            if borrowed.is_ok() { let _ = save(1).await; }
            *borrowed
        }
        with_the_standard_macro {
            let result = batch().await;
            if matches!(result, Ok(_)) { let _ = save(1).await; }
            result
        }
        with_a_path {
            let result = batch().await;
            if !std::matches!(&result, Err(_)) { let _ = save(1).await; }
            result
        }
        in_a_chain {
            let result = batch().await;
            if let Ok(value) = result && !result.is_err() { let _ = save(value).await; }
            result
        }
        in_an_alternative { let result = batch().await; if result.is_err() || matches!(result, Err(_)) { result?; } let _ = save(1).await; result }
    }
    check! {
        (on_ok(Read = exactly(4), Write = at_most(1)), on_err(Read = between(1, 4)))
        [Some((4..=4, 0..=1)), Some((1..=4, 0..=0))];
        and_something_else {
            let result = batch().await;
            if chosen().await == Ok(true) && result.is_ok() { let _ = save(1).await; }
            result
        }
    }
}

#[test]
fn each_iteration_has_its_own_result() {
    check! {
        (on_ok(Read = exactly(12)), on_err(Read = between(1, 12)))
        [Some((12..=12, 0..=0)), Some((1..=12, 0..=0))];
        process { for _ in 0..3 { let result = batch().await; result?; } Ok(1) }
        process_nested {
            for _ in 0..1 { for _ in 0..3 { let result = batch().await; let _ = logged().await; result?; } }
            Ok(1)
        }
    }
    check! {
        (on_ok(Read = between(4, 12)), on_err(Read = between(3, 12)))
        [Some((4..=12, 0..=0)), Some((3..=12, 0..=0))];
        retry {
            for _ in 0..2 {
                let result = batch().await;
                if let Ok(value) = result { return Ok(value); }
            }
            batch().await
        }
    }
    check! {
        (Read = between(3, 12)) [Some((3..=12, 0..=0)), None];
        ignored { for _ in 0..3 { let _result = batch().await; } Ok(1) }
        continued { for _ in 0..3 { let result = batch().await; if result.is_err() { continue; } } Ok(1) }
    }
    check! {
        (on_ok(Read = exactly(4)), on_err(Read = between(1, 4))) FORWARDED;
        declared_before { let result = batch().await; for _ in 0..2 { let _ = result; } result }
        inspected_within { let result = batch().await; for _ in 0..2 { result?; } result }
        inspected_by_the_loop { let result = batch().await; while result.is_err() { return result; } result }
        inspected_and_left { let result = batch().await; for _ in 0..2 { if result.is_ok() { break; } } result }
    }
    check! {
        (Read = between(1, 4)) FORWARDED;
        not_followed_by_a_question_mark { let result = batch().await; for _ in 0..2 { if result.is_err() { break; } } result.and_then(Ok) }
    }
    check! {
        (on_ok(Read = exactly(16)), on_err(Read = between(2, 16)))
        [Some((16..=16, 0..=0)), Some((2..=16, 0..=0))];
        two_pending {
            for _ in 0..2 {
                let first = batch().await;
                let second = batch().await;
                second?;
                first?;
            }
            Ok(1)
        }
    }
    check! {
        (on_ok(Read = between(4, 8)), on_err(Read = between(2, 8)))
        [Some((4..=8, 0..=0)), Some((2..=8, 0..=0))];
        broken_off {
            let mut last = Err(());
            for _ in 0..2 {
                let result = batch().await;
                last = result;
                if result.is_ok() { return Ok(1); }
            }
            last?;
            Err(())
        }
    }
}

/// An iteration is described on its own. Its effects must not be confused with those of the results from
/// outside, and none of them must get lost.
#[test]
fn an_iteration_can_decide_with_results_from_outside() {
    #[effect]
    #[requires(Store)]
    #[effects(Write = exactly(1))]
    async fn written() -> Result<u32, ()> {
        save(1).await.map(|()| 1)
    }

    check! {
        (on_ok(Read = exactly(3), Write = exactly(1)), on_err(Read = between(1, 3), Write = exactly(1)))
        [Some((3..=3, 1..=1)), Some((1..=3, 1..=1))];
        with_one {
            let first = written().await;
            for _ in 0..3 {
                let own = extra_read().await;
                if own.is_err() && first.is_err() { return first; }
            }
            first
        }
    }
    check! {
        (on_ok(Read = exactly(3), Write = exactly(2)), on_err(Read = between(1, 3), Write = exactly(2)))
        [Some((3..=3, 2..=2)), Some((1..=3, 2..=2))];
        with_both {
            let first = written().await;
            let second = written().await;
            for _ in 0..3 {
                let own = extra_read().await;
                if own.is_err() && second.is_err() { return second; }
            }
            first?;
            second
        }
        with_either {
            let first = written().await;
            let second = written().await;
            for _ in 0..3 {
                let own = extra_read().await;
                if own.is_ok() || second.is_ok() { continue; }
                return second;
            }
            first?;
            second
        }
        with_neither {
            let first = written().await;
            let second = written().await;
            for _ in 0..3 {
                let own = extra_read().await;
                if !(own.is_ok() || first.is_ok()) { return first; }
            }
            first?;
            second
        }
        with_patterns {
            let first = written().await;
            let second = written().await;
            for _ in 0..3 {
                let own = extra_read().await;
                if let Err(()) = own && let Err(()) = second { return second; }
            }
            first?;
            second
        }
    }
}

#[test]
fn a_block_can_decide_with_a_variable_of_its_own() {
    check! {
        (on_ok(Read = exactly(4)), on_err(Read = between(1, 4), Write = exactly(1)))
        [Some((4..=4, 0..=0)), Some((1..=4, 1..=1))];
        by_if_let {
            let first = batch().await;
            if let Ok(()) = ({
                if first.is_err() { save(1).await?; }
                let second = logged().await;
                second
            }) {}
            first
        }
        by_match {
            let first = batch().await;
            match { if first.is_err() { save(1).await?; } { let second = logged().await; second } } {
                Ok(()) => first,
                Err(()) => first,
            }
        }
        by_while_let {
            let first = batch().await;
            if first.is_err() { save(1).await?; }
            while let Err(()) = ({ let second = logged().await; second }) { return first; }
            first
        }
        by_matches {
            let first = batch().await;
            let second = { if first.is_err() { save(1).await?; } let third = logged().await; third };
            if matches!(second, Ok(())) { first } else { first }
        }
    }
}

/// The effects of the branch belong to the result that matters first. That is the one that is returned.
#[test]
fn a_look_without_consequences_changes_nothing() {
    check! {
        (on_ok(Read = exactly(4), Write = at_most(1)), on_err(Read = between(1, 4)))
        [Some((4..=4, 0..=1)), Some((1..=4, 0..=0))];
        not_at_all {
            let first = batch().await;
            let _second = if first.is_ok() && chosen().await.unwrap_or(false) { save(1).await } else { Err(()) };
            first
        }
        by_an_empty_branch {
            let first = batch().await;
            let second = if first.is_ok() && chosen().await.unwrap_or(false) { save(1).await } else { Err(()) };
            if second.is_ok() {}
            first
        }
        by_values {
            let first = batch().await;
            let second = if first.is_ok() && chosen().await.unwrap_or(false) { save(1).await } else { Err(()) };
            let _ = if second.is_ok() { 1 } else { 2 };
            first
        }
        by_a_message {
            let first = batch().await;
            let second = if first.is_ok() && chosen().await.unwrap_or(false) { save(1).await } else { Err(()) };
            if let Err(()) = &second { eprintln!("not saved"); }
            first
        }
        by_a_match {
            let first = batch().await;
            let second = if first.is_ok() && chosen().await.unwrap_or(false) { save(1).await } else { Err(()) };
            match second { Ok(_) => {} Err(()) => eprintln!("not saved") }
            first
        }
        by_matches {
            let first = batch().await;
            let second = if first.is_ok() && chosen().await.unwrap_or(false) { save(1).await } else { Err(()) };
            if !matches!(second, Ok(())) { eprintln!("not saved"); }
            first
        }
        by_several_conditions {
            let first = batch().await;
            let second = if first.is_ok() && chosen().await.unwrap_or(false) { save(1).await } else { Err(()) };
            if second.is_ok() && first.is_ok() || (second.is_err()) {}
            first
        }
        by_a_block {
            let first = batch().await;
            let second = if first.is_ok() && chosen().await.unwrap_or(false) { save(1).await } else { Err(()) };
            if { let third = second; third.is_ok() } {}
            first
        }
        within_a_branch {
            let first = batch().await;
            let second = if first.is_ok() && chosen().await.unwrap_or(false) { save(1).await } else { Err(()) };
            if first.is_err() { if second.is_ok() {} }
            first
        }
    }
}

/// The operations after `&&` and `||` are never reached, like those in an `if false`.
#[test]
fn a_condition_that_is_never_evaluated_needs_no_declaration() {
    check! {
        (on_ok(Read = exactly(4)), on_err(Read = between(1, 4))) FORWARDED;
        in_a_branch { if false { let _ = save(1).await; } batch().await }
        by_a_pattern { if false && let Ok(()) = save(1).await {} batch().await }
        by_an_alternative { if true || save(1).await == Ok(()) {} batch().await }
        by_a_method { if false && { let result = save(1).await; result.is_ok() } {} batch().await }
        by_a_known_result {
            let known = Ok::<u32, ()>(1);
            if known.is_err() && let Ok(()) = save(1).await {}
            batch().await
        }
        by_a_forwarded_result {
            let result = batch().await;
            result?;
            if let Err(()) = result && let Ok(()) = save(1).await {}
            result
        }
        by_a_match {
            let result = batch().await;
            match result {
                Ok(_) if result.is_err() => {}
                Ok(_) => { if result.is_err() && true && let Ok(()) = save(1).await {} }
                Err(()) => {}
            }
            result
        }
    }
}

#[test]
fn a_conditional_block_has_variables_of_its_own() {
    check! {
        (on_ok(Read = exactly(4)), on_err(Read = between(1, 4))) FORWARDED;
        with_a_result_from_outside {
            let result = batch().await;
            #[cfg(all())]
            {
                result?;
                if result.is_err() { save(1).await?; }
            }
            result
        }
        with_a_copy {
            let result = batch().await;
            #[cfg(all())]
            {
                let other = result;
                if other.is_ok() { return result; }
                if result.is_ok() { save(1).await?; }
            }
            result
        }
    }
    check! {
        (on_ok(Read = exactly(4), Write = exactly(1)), on_err(Read = between(1, 4)))
        [Some((4..=4, 1..=1)), Some((1..=4, 0..=0))];
        in_a_block {
            #[cfg(all())]
            {
                let result = batch().await;
                result?;
            }
            let _ = save(1).await;
            Ok(1)
        }
        in_a_value {
            #[cfg(all())]
            let _value = { let result = batch().await; result? };
            let _ = save(1).await;
            Ok(1)
        }
        with_a_known_outcome {
            let result = batch().await;
            #[cfg(all())]
            {
                if result.is_ok() { let _ = save(1).await; }
                ({ let other = Err::<(), ()>(()); if result.is_ok() { return result; } other })?;
            }
            save(1).await?;
            save(1).await?;
            result
        }
        in_several_configurations {
            #[cfg(all())]
            {
                let result = batch().await;
                #[cfg(any())]
                { let result = save(1).await; result?; }
                #[cfg(all())]
                { let other = result; if other.is_err() { return other; } }
                result?;
            }
            #[cfg(any())]
            {
                let result = save(1).await;
                if result.is_err() { return Err(()); }
            }
            let _ = save(1).await;
            Ok(1)
        }
    }
}

#[test]
fn a_value_can_decide_that_depends_on_a_variable() {
    check! {
        (on_ok(Read = exactly(4)), on_err(Read = between(1, 4))) FORWARDED;
        by_a_success {
            let result = batch().await;
            if let Ok(_) = Ok::<_, ()>(result?) {}
            if result.is_err() { save(1).await?; }
            result
        }
        by_an_error {
            let result = batch().await;
            match Err::<(), _>(result?) { Ok(()) => return Err(()), Err(_) => {} }
            if result.is_err() { save(1).await?; }
            result
        }
        by_something_unknown {
            let result = batch().await;
            if let Ok(_) = ({ let value = result?; u32::try_from(u64::from(value)) }) {}
            if result.is_err() { save(1).await?; }
            result
        }
        by_a_method {
            let result = batch().await;
            if let Ok(_) = Ok::<_, ()>(result?).map(|sum| sum + 1) {}
            if result.is_err() { save(1).await?; }
            result
        }
    }
}

/// A pattern with a constant of this kind is an error if the function relies on it.
#[test]
#[allow(non_upper_case_globals, reason = "they look like variables")]
fn a_variable_that_is_hidden_is_not_inspected() {
    const limit: u32 = 1;
    check! {
        (on_ok(Read = between(5, 8)), on_err(Read = between(2, 8)))
        [Some((5..=8, 0..=0)), Some((2..=8, 0..=0))];
        by_a_tuple {
            let result = batch().await;
            if let Ok(limit) = ({ let (result, _) = (batch().await, 0); result }) {}
            result
        }
        by_a_late_value {
            let result = batch().await;
            if let Ok(limit) = ({
                let value = batch().await;
                let result: Result<u32, ()>;
                result = value;
                result
            }) {}
            result
        }
        by_an_arm {
            let result = batch().await;
            if let Ok(limit) = (match Some(batch().await) {
                Some(result) => result,
                None => unreachable!(),
            }) {}
            result
        }
        by_a_condition {
            let result = batch().await;
            if let Ok(limit) = (if let (true, Some(result)) = (true, Some(batch().await)) {
                result
            } else {
                unreachable!()
            }) {}
            result
        }
        by_an_item {
            let result = batch().await;
            let _ = batch().await;
            if let Ok(limit) = ({ const result: Result<u32, ()> = Ok(2); result }) {}
            result
        }
    }
}

#[test]
fn a_place_that_is_never_reached_needs_no_declaration() {
    check! {
        (on_ok(Read = exactly(4)), on_err(Read = between(1, 4))) FORWARDED;
        after_a_return {
            #[cfg(all())] let _value: u32 = return batch().await;
            let result = batch().await;
            if result.is_ok() {}
            save(1).await?;
            result
        }
        after_several_results {
            #[cfg(all())] let _value: u32 = return batch().await;
            let first = batch().await;
            let second = batch().await;
            save(1).await?;
            first.and(second)
        }
        after_a_loop_that_runs {
            for _ in 0..3 { return batch().await; }
            let result = batch().await;
            if result.is_ok() {}
            save(1).await?;
            result
        }
        in_a_loop {
            #[cfg(all())] let _value: u32 = return batch().await;
            for _ in 0..3 {
                let result = batch().await;
                if result.is_ok() { save(1).await?; }
            }
            Ok(1)
        }
        after_an_earlier_result {
            let result = batch().await;
            #[cfg(all())] let _value: u32 = return result;
            {
                let other = logged().await;
                if result.is_ok() { save(1).await?; }
                if other.is_ok() { save(1).await?; }
            }
            save(1).await?;
            Ok(1)
        }
        after_an_inner_result {
            let result = batch().await;
            #[cfg(all())] let _value: u32 = return result;
            let other = logged().await;
            { let inner = batch().await; if inner.is_ok() {} }
            save(1).await?;
            if other.is_ok() { result } else { Ok(1) }
        }
        after_a_choice_between_results {
            let result = batch().await;
            #[cfg(all())] let _value: u32 = return result;
            let other = logged().await;
            let chosen = if other.is_ok() == true { result } else { batch().await };
            save(1).await?;
            if other.is_ok() { chosen } else { Ok(1) }
        }
        after_both_ways {
            let result = batch().await;
            let other = if result.is_ok() {
                #[cfg(all())] let _value: u32 = return result;
                logged().await
            } else {
                #[cfg(all())] let _value: u32 = return result;
                batch().await.map(drop)
            };
            save(1).await?;
            other.map(|()| 1)
        }
    }
}

mod names {
    //! Functions that check something else than the names suggest, but have the right contract.

    use super::{HasStore, Read, Store, batch, effect};

    /// Two variables that look the same.
    macro_rules! shadow {
        ($value:expr) => {
            let result: Result<u32, ()> = $value;
            let _ = result;
        };
    }

    #[effect]
    #[requires(Store)]
    #[effects(on_ok(Read = exactly(4)), on_err(Read = between(1, 4)))]
    pub async fn by_a_macro() -> Result<u32, ()> {
        let result = batch().await;
        shadow!(Ok(1));
        result
    }

    #[effect]
    #[requires(Store)]
    #[effects(on_ok(Read = exactly(4)), on_err(Read = between(1, 4)))]
    pub async fn by_a_parameter(result: u32) -> Result<u32, ()> {
        let _ = result;
        let result = batch().await;
        result
    }

    #[effect]
    #[requires(Store)]
    #[effects(Read = between(1, 4))]
    pub async fn by_a_condition() -> Result<u32, ()> {
        let result = batch().await;
        #[cfg(any())]
        let result: Result<u32, ()> = Err(());
        result
    }

    /// The whole function comes from a macro, and so does its variable.
    macro_rules! function {
        ($name:ident, $variable:ident) => {
            #[effect]
            #[requires(Store)]
            #[effects(on_ok(Read = exactly(4)), on_err(Read = between(1, 4)))]
            #[allow(clippy::almost_swapped)]
            pub async fn $name() -> Result<u32, ()> {
                let $variable = batch().await;
                let result = $variable;
                let $variable = result;
                $variable
            }
        };
    }

    function!(expanded, result);
    function!(expanded_with_another_name, other);
}

#[test]
fn macros_do_not_confuse_variables() {
    assert_eq!(observe_outcomes!(names::by_a_macro()), FORWARDED);
    assert_eq!(observe_outcomes!(names::by_a_parameter(1)), FORWARDED);
    assert_eq!(observe_outcomes!(names::by_a_condition()), FORWARDED);
    assert_eq!(observe_outcomes!(names::expanded()), FORWARDED);
    assert_eq!(
        observe_outcomes!(names::expanded_with_another_name()),
        FORWARDED
    );
}

/// An effect argument, a value that cannot be copied, and types that only the caller knows.
#[test]
fn a_generic_result_is_stored() {
    #[effect(env = "env: R")]
    #[effects(on_ok(Read = exactly(4), Write = exactly(1)), on_err(Read = between(1, 4), Write = at_most(1)))]
    async fn forward<R, T, E>(
        effect: Effect<
            impl Computation<
                R,
                Output = T,
                Error = E,
                Grade = grade!(on_ok(Read = exactly(4)), on_err(Read = between(1, 4))),
            >,
        >,
    ) -> Result<Vec<T>, E>
    where
        R: HasStore + Copy,
    {
        let result = env.provide_to(effect).await;
        if result.is_err() {
            return result.map(|value| vec![value]);
        }
        let saved = env.provide_to(save(1)).await;
        let value = result?;
        let _ = saved;
        Ok(vec![value])
    }

    let expected = [Some((4..=4, 1..=1)), Some((1..=4, 0..=0))];
    assert_eq!(observe_outcomes!(forward(batch())), expected);
}
