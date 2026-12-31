//! Uses names that look like the variants of `Result`, but are something else.
//!
//! Whoever trusts these names believes every contract in this file, and all of them are wrong when the
//! functions run.

use efekt::{effect, service};

pub struct Read;

#[service]
pub trait Store {
    #[emits(Read)]
    async fn read(&self) -> Result<u32, u32>;
}

/// Reads twice if it succeeds, and once if it fails.
#[effect]
#[requires(Store)]
#[effects(on_ok(Read = exactly(2)), on_err(Read = exactly(1)))]
pub async fn load() -> Result<u32, u32> {
    let value = env.store().read().await?;
    Ok(value + env.store().read().await.unwrap_or(0))
}

/// A function with the name of a variant, which returns the other one.
mod functions {
    use super::{Read, effect};

    #[allow(non_snake_case)]
    fn Ok(value: u32) -> Result<u32, u32> {
        Err(value)
    }

    #[effect]
    #[effects(on_ok(), on_err(Read = exactly(1)))]
    pub async fn last() -> Result<u32, u32> {
        Ok(1)
    }

    #[effect]
    #[effects(on_ok(), on_err(Read = exactly(1)))]
    pub async fn returned(early: bool) -> Result<u32, u32> {
        if early {
            return Ok(1);
        }
        Result::Ok(2)
    }
}

/// Imports both variants with the name of the other one.
mod swapped {
    use Result::{Err as Ok, Ok as Err};

    use super::{HasStore, Read, Store, effect, load};

    #[effect]
    #[effects(on_ok(), on_err(Read = exactly(1)))]
    pub async fn constructed() -> Result<u32, u32> {
        Ok(1)
    }

    #[effect]
    #[requires(Store)]
    #[effects(on_ok(Read = exactly(2)), on_err(Read = exactly(1)))]
    pub async fn matched() -> Result<u32, u32> {
        match load().await {
            Ok(value) => Result::Ok(value),
            Err(error) => Result::Err(error),
        }
    }

    #[effect]
    #[requires(Store)]
    #[effects(on_ok(Read = exactly(2)), on_err(Read = exactly(1)))]
    pub async fn matched_once() -> Result<u32, u32> {
        let Ok(value) = load().await else {
            return Result::Err(1);
        };
        Result::Ok(value)
    }
}

/// An associated function, in a type that is called like `Result`.
mod associated {
    use super::{Read, effect};

    struct Result;

    #[allow(non_snake_case)]
    impl Result {
        fn Ok(value: u32) -> core::result::Result<u32, u32> {
            Err(value)
        }
    }

    #[effect]
    #[effects(on_ok(), on_err(Read = exactly(1)))]
    pub async fn forged() -> core::result::Result<u32, u32> {
        Result::Ok(1)
    }
}

/// The name is only wrong in one block.
mod blocks {
    use super::{Read, effect};

    #[effect]
    #[effects(on_ok(), on_err(Read = exactly(1)))]
    pub async fn shadowed(early: bool) -> Result<u32, u32> {
        if early {
            use Result::Err as Ok;
            return Ok(1);
        }
        Ok(2)
    }
}

/// A constant looks like a variable that matches every value.
mod constants {
    use super::{HasStore, Read, Store, effect, load};

    #[allow(non_upper_case_globals)]
    const value: u32 = 1;

    #[effect]
    #[requires(Store)]
    #[effects(on_ok(Read = exactly(2)), on_err(Read = exactly(1)))]
    pub async fn matched() -> Result<u32, u32> {
        match load().await {
            Ok(value) => Ok(value),
            _ => Err(2),
        }
    }
}

fn main() {}
