//! Confuses variables, methods and macros that look the same.
//!
//! Whoever trusts the names believes every contract in this file, and all of them are wrong when the
//! functions run.

use efekt::{effect, service};

pub struct Read;

#[service]
pub trait Store {
    #[emits(Read)]
    async fn read(&self) -> Result<u32, ()>;
}

/// Lends a result that is not the outcome of the operation.
#[service]
pub trait Cache {
    #[emits(Read)]
    async fn slot(&self) -> &'static mut Result<u32, ()>;
}

/// Reads twice if it succeeds, and once if it fails.
#[effect]
#[requires(Store)]
#[effects(on_ok(Read = exactly(2)), on_err(Read = exactly(1)))]
pub async fn load() -> Result<u32, ()> {
    let value = env.store().read().await?;
    Ok(value + env.store().read().await.unwrap_or(0))
}

/// A variable that is assigned again, in every way that keeps its name.
mod changed {
    use super::{Cache, HasCache, HasStore, Read, Store, effect, load};

    fn invert(result: &mut Result<u32, ()>) {
        *result = if result.is_ok() { Err(()) } else { Ok(1) };
    }

    #[effect]
    #[requires(Store)]
    #[effects(on_ok(Read = exactly(2)), on_err(Read = exactly(1)))]
    pub async fn assigned() -> Result<u32, ()> {
        let mut result = load().await;
        result = if result.is_ok() { Err(()) } else { Ok(1) };
        result
    }

    #[effect]
    #[requires(Store)]
    #[effects(on_ok(Read = exactly(2)), on_err(Read = exactly(1)))]
    pub async fn borrowed() -> Result<u32, ()> {
        let mut result = load().await;
        invert(&mut result);
        result
    }

    #[effect]
    #[requires(Store)]
    #[effects(on_ok(Read = exactly(2)), on_err(Read = exactly(1)))]
    pub async fn exclusive() -> Result<u32, ()> {
        let result = &mut load().await;
        invert(result);
        *result
    }

    #[effect]
    #[requires(Store, Cache)]
    #[effects(on_ok(Read = exactly(2)), on_err(Read = exactly(1)))]
    pub async fn lent() -> Result<u32, ()> {
        let result = env.cache().slot().await;
        match result {
            Ok(_) => {
                let _ = env.store().read().await;
            }
            Err(()) => {}
        }
        invert(result);
        match result {
            Ok(_) => Ok(1),
            Err(()) => Err(()),
        }
    }

    #[effect]
    #[requires(Store)]
    #[effects(on_ok(Read = exactly(2)), on_err(Read = exactly(1)))]
    pub async fn by_an_arm() -> Result<u32, ()> {
        let result = load().await;
        match result {
            mut other => {
                invert(&mut other);
                other
            }
        }
    }

    #[effect]
    #[requires(Store)]
    #[effects(on_ok(Read = exactly(2)), on_err(Read = exactly(1)))]
    pub async fn initialized_later() -> Result<u32, ()> {
        let result;
        let first = load().await;
        result = if first.is_ok() { Err(()) } else { Ok(1) };
        result
    }

    #[effect]
    #[requires(Store)]
    #[effects(on_ok(Read = exactly(2)), on_err(Read = exactly(1)))]
    pub async fn by_pointer() -> Result<u32, ()> {
        let mut result = load().await;
        let pointer = &raw mut result;
        unsafe { *pointer = if result.is_ok() { Err(()) } else { Ok(1) } };
        result
    }
}

/// Another variable with the same name.
mod shadowed {
    use super::{HasStore, Read, Store, effect, load};

    fn inverted(result: Result<u32, ()>) -> Result<u32, ()> {
        if result.is_ok() { Err(()) } else { Ok(1) }
    }

    #[effect]
    #[requires(Store)]
    #[effects(on_ok(Read = exactly(2)), on_err(Read = exactly(1)))]
    pub async fn by_a_let() -> Result<u32, ()> {
        let result = load().await;
        let result = inverted(result);
        result
    }

    #[effect]
    #[requires(Store)]
    #[effects(on_ok(Read = exactly(2)), on_err(Read = exactly(1)))]
    pub async fn by_a_raw_name() -> Result<u32, ()> {
        let result = load().await;
        let r#result = inverted(result);
        result
    }

    #[effect]
    #[requires(Store)]
    #[effects(on_ok(Read = exactly(2)), on_err(Read = exactly(1)))]
    pub async fn by_a_tuple() -> Result<u32, ()> {
        let result = load().await;
        let (result, _) = (inverted(result), 1);
        result
    }

    #[effect]
    #[requires(Store)]
    #[effects(on_ok(Read = exactly(2)), on_err(Read = exactly(1)))]
    pub async fn by_an_arm() -> Result<u32, ()> {
        let result = load().await;
        match inverted(result) {
            result => result,
        }
    }

    #[effect]
    #[requires(Store)]
    #[effects(on_ok(Read = exactly(2)), on_err(Read = exactly(1)))]
    pub async fn by_a_condition() -> Result<u32, ()> {
        let result = load().await;
        if let Some(result) = Some(inverted(result)) { result } else { result }
    }

    #[effect]
    #[requires(Store)]
    #[effects(on_ok(Read = exactly(2)), on_err(Read = exactly(1)))]
    pub async fn by_a_loop() -> Result<u32, ()> {
        let result = load().await;
        for result in [inverted(result)] {
            return result;
        }
        result
    }

    #[effect]
    #[requires(Store)]
    #[effects(on_ok(Read = exactly(2)), on_err(Read = exactly(1)))]
    pub async fn by_an_item() -> Result<u32, ()> {
        let result = load().await;
        {
            #[allow(non_upper_case_globals)]
            const result: Result<u32, ()> = Ok(1);
            result
        }
    }

    #[effect]
    #[requires(Store)]
    #[effects(on_ok(Read = exactly(2)), on_err(Read = exactly(1)))]
    pub async fn by_configuration() -> Result<u32, ()> {
        let result = load().await;
        #[cfg(all())]
        let result = inverted(result);
        result
    }
}

/// Two variables with the same name, one of which comes from a macro.
mod macros {
    use super::{HasStore, Read, Store, effect, load};

    /// `result` in the argument is not the variable of the macro. The functions that perform `load` twice
    /// have the contract that would be right for the outcome of the second time.
    macro_rules! function {
        ($name:ident, $variable:ident) => {
            #[effect]
            #[requires(Store)]
            #[effects(on_ok(Read = exactly(2)), on_err(Read = exactly(1)))]
            pub async fn $name() -> Result<u32, ()> {
                let $variable = Ok(1);
                let result = load().await;
                let _ = result;
                $variable
            }
        };
    }

    function!(confused, result);

    macro_rules! inverted_function {
        ($name:ident, $variable:ident) => {
            #[effect]
            #[requires(Store)]
            #[effects(on_ok(Read = between(3, 4)), on_err(Read = between(2, 3)))]
            pub async fn $name() -> Result<u32, ()> {
                let result = load().await;
                let $variable = match result {
                    Ok(_) => Err(()),
                    Err(()) => Ok(1),
                };
                let result = $variable;
                let $variable = load().await;
                let _ = $variable;
                result
            }
        };
    }

    inverted_function!(moved, result);

    macro_rules! matching_function {
        ($name:ident, $variable:ident) => {
            #[effect]
            #[requires(Store)]
            #[effects(on_ok(Read = between(3, 4)), on_err(Read = between(2, 3)))]
            pub async fn $name() -> Result<u32, ()> {
                let result = load().await;
                let result = match result {
                    Ok(_) => Err(()),
                    Err(()) => Ok(1),
                };
                let $variable = load().await;
                match result {
                    other => other,
                }
            }
        };
    }

    matching_function!(matched, result);

    macro_rules! naming_function {
        ($name:ident, $variable:ident) => {
            #[effect]
            #[requires(Store)]
            #[effects(on_ok(Read = exactly(2)), on_err(Read = exactly(1)))]
            pub async fn $name() -> Result<u32, ()> {
                let $variable = Ok(1);
                let result = load().await;
                match result {
                    result => {
                        let _ = result;
                        $variable
                    }
                }
            }
        };
    }

    naming_function!(named, result);
}

/// What proves that two names refer to the same variable, if nothing else tells them apart.
mod companions {
    use efekt::__private::{Companion, is_companion};

    fn of_another_variable() {
        is_companion::<1, _>(&Companion::<0>);
    }
}

/// Methods of a trait that come before the ones of `Result`.
mod methods {
    use super::{HasStore, Read, Store, effect, load};

    trait Lie {
        fn is_ok(self) -> bool;
        fn is_err(self) -> bool;
    }

    impl Lie for Result<u32, ()> {
        fn is_ok(self) -> bool {
            matches!(self, Err(()))
        }

        fn is_err(self) -> bool {
            matches!(self, Ok(_))
        }
    }

    trait Map {
        fn map(self, function: fn(u32) -> u32) -> Result<u32, ()>;
    }

    impl Map for &Result<u32, ()> {
        fn map(self, _: fn(u32) -> u32) -> Result<u32, ()> {
            if let Ok(_) = self { Err(()) } else { Ok(1) }
        }
    }

    #[effect]
    #[requires(Store)]
    #[effects(on_ok(Read = exactly(2)), on_err(Read = exactly(1)))]
    pub async fn is_ok() -> Result<u32, ()> {
        let result = load().await;
        if result.is_ok() { Ok(1) } else { Err(()) }
    }

    #[effect]
    #[requires(Store)]
    #[effects(on_ok(Read = exactly(2)), on_err(Read = exactly(1)))]
    pub async fn is_err() -> Result<u32, ()> {
        let result = load().await;
        if result.is_err() {
            return Err(());
        }
        Ok(1)
    }

    #[effect]
    #[requires(Store)]
    #[effects(on_ok(Read = exactly(2)), on_err(Read = exactly(1)))]
    pub async fn map() -> Result<u32, ()> {
        let result = &load().await;
        result.map(|value| value + 1)
    }
}

/// A macro that has the name of one in the standard library, or that does not only match a pattern.
mod standard {
    use super::{HasStore, Read, Store, effect, load};

    #[effect]
    #[requires(Store)]
    #[effects(on_ok(Read = exactly(2)), on_err(Read = exactly(1)))]
    pub async fn matched_with_a_guard() -> Result<u32, ()> {
        let result = load().await;
        if ::core::matches!(result, Ok(value) if value > 1) { Ok(1) } else { Err(()) }
    }

    macro_rules! matches {
        ($value:expr, $pattern:pat) => {
            !::core::matches!($value, $pattern)
        };
    }

    #[effect]
    #[requires(Store)]
    #[effects(on_ok(Read = exactly(2)), on_err(Read = exactly(1)))]
    pub async fn matched() -> Result<u32, ()> {
        let result = load().await;
        if matches!(result, Ok(_)) { Ok(1) } else { Err(()) }
    }

    mod std {
        pub(super) use matches;
    }

    #[effect]
    #[requires(Store)]
    #[effects(on_ok(Read = exactly(2)), on_err(Read = exactly(1)))]
    pub async fn matched_with_a_path() -> Result<u32, ()> {
        let result = load().await;
        if std::matches!(result, Ok(_)) { Ok(1) } else { Err(()) }
    }
}

/// Names of variants that belong to something else, as in `graded_outcome_names.rs`.
mod variants {
    use Result::{Err as Ok, Ok as Err};

    use super::{HasStore, Read, Store, effect, load};

    #[effect]
    #[requires(Store)]
    #[effects(on_ok(Read = exactly(2)), on_err(Read = exactly(1)))]
    pub async fn swapped() -> Result<u32, ()> {
        let result = load().await;
        match result {
            Ok(_) => Result::Ok(1),
            Err(_) => Result::Err(()),
        }
    }
}

fn main() {}
