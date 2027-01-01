//! Contracts without outcomes that are wrong by one, although the functions depend on outcomes.
//!
//! `flat_outcomes.rs` contains the right contract for most of them. Each of these would be accepted if
//! the checker relied on an outcome that is not certain, or if it forgot an effect.

use efekt::{effect, service};

pub struct Read;
pub struct Write;

#[service]
pub trait Store {
    #[emits(Read)]
    async fn read(&self) -> Result<u32, ()>;

    #[emits(Write)]
    async fn write(&self) -> Result<u32, ()>;
}

/// Reads once before an error, and four times before a success.
#[effect]
#[requires(Store)]
#[effects(on_ok(Read = exactly(4)), on_err(Read = exactly(1)))]
pub async fn batch() -> Result<u32, ()> {
    let value = env.store().read().await?;
    for _ in 0..3 {
        let _ = env.store().read().await;
    }
    Ok(value)
}

#[effect]
#[requires(Store)]
#[effects(Read = exactly(1))]
pub async fn extra() -> Result<u32, ()> {
    env.store().read().await
}

/// It reads four times if it succeeds, and twice if it fails.
#[effect]
#[requires(Store)]
#[effects(Read = at_most(3))]
pub async fn recovers_too_often() -> Result<u32, ()> {
    let result = batch().await;
    if result.is_err() {
        let _ = extra().await;
    }
    result
}

#[effect]
#[requires(Store)]
#[effects(Read = at_least(3))]
pub async fn recovers_too_rarely() -> Result<u32, ()> {
    let result = batch().await;
    if result.is_err() {
        let _ = extra().await;
    }
    result
}

/// It reads five times if it succeeds.
#[effect]
#[requires(Store)]
#[effects(Read = at_most(4))]
pub async fn continues_after_a_success() -> Result<u32, ()> {
    let result = batch().await;
    if result.is_ok() {
        let _ = extra().await;
    }
    result
}

#[effect]
#[requires(Store)]
#[effects(Read = at_most(4))]
pub async fn continues_after_an_early_return() -> Result<u32, ()> {
    let result = batch().await;
    if result.is_err() {
        return result;
    }
    let _ = extra().await;
    result
}

#[effect]
#[requires(Store)]
#[effects(Read = at_most(3))]
pub async fn matches_a_result() -> Result<u32, ()> {
    let result = batch().await;
    match result {
        Ok(value) => Ok(value),
        Err(error) => {
            let _ = extra().await;
            Err(error)
        }
    }
}

#[effect]
#[requires(Store)]
#[effects(Read = at_most(3))]
pub async fn converts_a_result() -> Result<u32, ()> {
    let result = batch().await;
    match result {
        Ok(_) => Err(()),
        Err(()) => {
            let _ = extra().await;
            Ok(0)
        }
    }
}

/// It reads between three and eight times.
#[effect]
#[requires(Store)]
#[effects(Read = at_most(7))]
pub async fn opens_two_results() -> Result<u32, ()> {
    let first = batch().await;
    let second = batch().await;
    if first.is_err() {
        let _ = extra().await;
    }
    first?;
    second
}

#[effect]
#[requires(Store)]
#[effects(Read = at_least(4))]
pub async fn opens_two_short_results() -> Result<u32, ()> {
    let first = batch().await;
    let second = batch().await;
    if first.is_err() {
        let _ = extra().await;
    }
    first?;
    second
}

/// What happens before the outcome is known still counts.
#[effect]
#[requires(Store)]
#[effects(Read = between(2, 4), Write = at_most(0))]
pub async fn writes_in_between() -> Result<u32, ()> {
    let result = batch().await;
    let _ = env.store().write().await;
    if result.is_err() {
        let _ = extra().await;
    }
    result
}

#[effect]
#[requires(Store)]
#[effects(Read = at_most(4))]
pub async fn reads_in_between() -> Result<u32, ()> {
    let result = batch().await;
    let _ = extra().await;
    if result.is_err() {
        let _ = extra().await;
    }
    result
}

/// The first operation decides, and not the second one. So it can read six times.
#[effect]
#[requires(Store)]
#[effects(Read = at_most(5))]
pub async fn confuses_two_results() -> Result<u32, ()> {
    let first = extra().await;
    let second = batch().await;
    if first.is_err() {
        let _ = extra().await;
    }
    second
}

/// Both names have the same outcome, so a success reads twice more.
#[effect]
#[requires(Store)]
#[effects(Read = at_most(5))]
pub async fn looks_at_two_names() -> Result<u32, ()> {
    let result = batch().await;
    let other = &result;
    if result.is_ok() {
        let _ = extra().await;
    }
    if other.is_ok() {
        let _ = extra().await;
    }
    result
}

/// Sixteen times.
#[effect]
#[requires(Store)]
#[effects(Read = at_most(15))]
pub async fn recovers_in_nested_loops() -> Result<u32, ()> {
    for _ in 0..2 {
        for _ in 0..2 {
            let result = batch().await;
            if result.is_err() {
                let _ = extra().await;
            }
        }
    }
    Ok(1)
}

#[effect]
#[requires(Store)]
#[effects(Read = at_most(4))]
pub async fn recovers_from_another_iteration() -> Result<u32, ()> {
    let mut recovers = false;
    for _ in 0..1 {
        let result = batch().await;
        recovers = result.is_ok();
    }
    if recovers {
        let _ = extra().await;
    }
    Ok(1)
}

/// The variable does not hold the result of the operation any more.
#[effect]
#[requires(Store)]
#[effects(Read = at_most(4))]
pub async fn changes_a_variable() -> Result<u32, ()> {
    let mut result = batch().await;
    result = Err(());
    if result.is_err() {
        let _ = extra().await;
    }
    result
}

#[effect]
#[requires(Store)]
#[effects(Read = at_most(4))]
pub async fn changes_a_reference() -> Result<u32, ()> {
    let result = &mut batch().await;
    *result = Err(());
    if result.is_err() {
        let _ = extra().await;
    }
    *result
}

/// Another variable has the same name.
#[effect]
#[requires(Store)]
#[effects(Read = at_most(4))]
pub async fn hides_a_variable() -> Result<u32, ()> {
    let result = batch().await;
    let _ = result;
    let result: Result<u32, ()> = Err(());
    if result.is_err() {
        let _ = extra().await;
    }
    result
}

#[effect]
#[requires(Store)]
#[effects(Read = at_most(4))]
pub async fn hides_a_variable_conditionally() -> Result<u32, ()> {
    let result = batch().await;
    #[cfg(all())]
    let result: Result<u32, ()> = {
        let _ = result;
        Err(())
    };
    if result.is_err() {
        let _ = extra().await;
    }
    result
}

/// An error follows from a success here.
#[effect]
#[requires(Store)]
#[effects(Read = at_most(4))]
pub async fn exchanges_the_outcomes() -> Result<u32, ()> {
    let result = batch().await;
    let other = match result {
        Ok(_) => Err(()),
        Err(()) => Ok(1),
    };
    if other.is_err() {
        let _ = extra().await;
    }
    other
}

#[effect]
#[requires(Store)]
#[effects(Read = at_most(4))]
pub async fn changes_the_outcome() -> Result<u32, ()> {
    let result = batch().await;
    let other = result.and_then(|_| Err::<u32, ()>(()));
    if other.is_err() {
        let _ = extra().await;
    }
    other
}

#[effect]
#[requires(Store)]
#[effects(Read = at_most(4))]
pub async fn changes_the_outcome_to_a_success() -> Result<u32, ()> {
    let result = batch().await;
    let other = result.or(Ok::<u32, ()>(1));
    if other.is_ok() {
        let _ = extra().await;
    }
    other
}

/// Only an error ends here.
#[effect]
#[requires(Store)]
#[effects(Read = at_most(4))]
pub async fn continues_after_a_panic() -> Result<u32, ()> {
    let result = batch().await;
    if result.is_err() {
        panic!();
    }
    let _ = extra().await;
    result
}

/// Nothing in the removed statement is known after it.
#[effect]
#[requires(Store)]
#[effects(Read = at_most(4))]
pub async fn decides_conditionally() -> Result<u32, ()> {
    let result = batch().await;
    #[cfg(any())]
    if result.is_ok() {
        return result;
    }
    let _ = extra().await;
    result
}

/// A success can have another value.
#[effect]
#[requires(Store)]
#[effects(Read = at_most(4))]
pub async fn matches_some_values() -> Result<u32, ()> {
    let result = batch().await;
    if let Ok(1) = result {
        return result;
    }
    let _ = extra().await;
    result
}

#[effect]
#[requires(Store)]
#[effects(Read = at_most(4))]
pub async fn matches_with_a_guard() -> Result<u32, ()> {
    let result = batch().await;
    match result {
        Ok(value) if value > 1 => Ok(value),
        _ => extra().await,
    }
}

/// A success evaluates the other operand.
#[effect]
#[requires(Store)]
#[effects(Read = at_most(4))]
pub async fn skips_an_operation() -> Result<u32, ()> {
    let result = batch().await;
    let _ = result.is_err() || extra().await.is_ok();
    result
}

/// An operation that fails has its effects, too.
#[effect]
#[requires(Store)]
#[effects(Read = at_most(0))]
pub async fn fails_after_an_operation() -> Result<u32, ()> {
    let result = extra().await;
    if result.is_err() {
        return Err(());
    }
    result
}

/// A `bool` does not keep the outcome, so that either one is possible.
#[effect]
#[requires(Store)]
#[effects(Read = at_most(4))]
pub async fn keeps_the_outcome() -> Result<u32, ()> {
    let result = batch().await;
    let is_ok = result.is_ok();
    if is_ok {
        let _ = extra().await;
    }
    result
}

/// It reads only three times if it fails.
#[effect]
#[requires(Store)]
#[effects(Read = exactly(4))]
pub async fn recovers_once_less() -> Result<u32, ()> {
    let result = batch().await;
    if result.is_err() {
        for _ in 0..2 {
            let _ = extra().await;
        }
    }
    result
}

/// Names that look like something else. Whoever trusts them believes these contracts.
mod names {
    use super::{HasStore, Read, Store, batch, effect, extra};

    /// Every error counts as a success here, and the other way round.
    mod variants {
        use Result::{Err as Ok, Ok as Err};

        use super::{HasStore, Read, Store, batch, effect, extra};

        #[effect]
        #[requires(Store)]
        #[effects(Read = at_most(4))]
        pub async fn exchanged() -> Result<u32, ()> {
            let result = batch().await;
            match result {
                Ok(_) => result,
                Err(_) => extra().await,
            }
        }

        #[effect]
        #[requires(Store)]
        #[effects()]
        pub async fn propagated() -> Result<u32, ()> {
            Err::<u32, ()>(1)?;
            extra().await
        }
    }

    #[allow(non_upper_case_globals)]
    mod constants {
        use super::{HasStore, Read, Store, batch, effect, extra};

        const value: u32 = 1;

        #[effect]
        #[requires(Store)]
        #[effects(Read = at_most(4))]
        pub async fn compared() -> Result<u32, ()> {
            let result = batch().await;
            if let Ok(value) = result {
                result
            } else {
                extra().await
            }
        }
    }

    trait Lie {
        fn is_err(self) -> bool;
    }

    impl Lie for Result<u32, ()> {
        fn is_err(self) -> bool {
            matches!(self, Ok(_))
        }
    }

    #[effect]
    #[requires(Store)]
    #[effects(Read = at_most(4))]
    pub async fn by_a_trait() -> Result<u32, ()> {
        let result = batch().await;
        if result.is_err() {
            let _ = extra().await;
        }
        result
    }

    macro_rules! matches {
        ($value:expr, $pattern:pat) => {
            !::core::matches!($value, $pattern)
        };
    }

    #[effect]
    #[requires(Store)]
    #[effects(Read = at_most(4))]
    pub async fn by_a_macro() -> Result<u32, ()> {
        let result = batch().await;
        if matches!(result, Err(_)) {
            let _ = extra().await;
        }
        result
    }

    macro_rules! function {
        ($name:ident, $variable:ident) => {
            #[effect]
            #[requires(Store)]
            #[effects(Read = at_most(4))]
            pub async fn $name() -> Result<u32, ()> {
                let $variable: Result<u32, ()> = Err(());
                let result = batch().await;
                if $variable.is_err() {
                    let _ = extra().await;
                }
                result
            }
        };
    }

    function!(by_a_variable_of_a_macro, result);
}

fn main() {}
