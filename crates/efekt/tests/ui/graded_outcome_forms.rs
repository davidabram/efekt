//! Writes contracts that depend on the outcome in every way that is supported.

#![deny(warnings)]

use efekt::{Computation, Effect, Environment, effect, grade, service};

pub struct Read;
pub struct Write;

#[service]
pub trait Store {
    #[emits(Read)]
    async fn read(&self) -> Result<u32, u8>;

    #[emits(Write)]
    async fn write(&self, value: u32) -> Result<(), u8>;
}

/// Every token of the function comes from a macro of the crate.
macro_rules! declare {
    ($name:ident, $value:expr) => {
        #[effect]
        #[requires(Store)]
        #[effects(on_ok(Read = exactly(1)), on_err(Read = exactly(1), Write = exactly(1)))]
        async fn $name() -> Result<u32, u8> {
            match env.store().read().await {
                Ok(value) => Ok(value + $value),
                Err(error) => {
                    let _ = env.store().write(1).await;
                    Err(error)
                }
            }
        }
    };
}

declare!(declared_by_a_macro, 1);

#[effect]
#[requires(Store)]
#[effects(on_ok(Read = exactly(1)), on_err(Read = exactly(1), Write = exactly(1)))]
async fn if_let() -> Result<u32, u8> {
    if let Ok(value) = env.store().read().await {
        Ok(value)
    } else {
        let _ = env.store().write(1).await;
        Err(1)
    }
}

/// Constants can have the names of the variables that the macro uses.
mod constants {
    use super::effect;

    #[allow(non_upper_case_globals)]
    pub const value: u32 = 1;
    #[allow(non_upper_case_globals)]
    pub const is_variant: bool = false;

    #[effect]
    #[effects(on_ok(), on_err())]
    pub async fn constant() -> Result<(u32, bool), u8> {
        Ok((value, is_variant))
    }
}

#[effect]
#[requires(Store)]
#[effects(on_ok(), on_err())]
async fn nothing() -> Result<(), u8> {
    Ok(())
}

#[effect]
#[requires(Store)]
#[effects(Read = exactly(1))]
#[effects(on_ok(Write = exactly(1)))]
#[effects(on_err(Write = at_most(1)))]
async fn three_attributes() -> Result<(), u8> {
    let value = env.store().read().await?;
    env.store().write(value).await
}

#[effect]
#[requires(Store)]
#[effects(
    on_err(Read = at_least(1), Write = unlimited,),
    on_ok(Read = between(1, 2), self::Write = unlimited),
)]
async fn every_bound(again: bool) -> std::result::Result<u32, u8> {
    let value = env.store().read().await?;
    if again {
        return env.store().read().await;
    }
    Result::Ok(value)
}

#[effect]
#[requires(Store)]
#[effects(on_ok(Read = exactly(1)), on_err(Read = exactly(1), Write = exactly(1)))]
async fn qualified() -> Result<u32, u8> {
    match env.store().read().await {
        core::result::Result::Ok(value) => std::result::Result::Ok(value),
        ::core::result::Result::Err(error) => {
            let _ = env.store().write(1).await;
            return Result::<u32, u8>::Err(error);
        }
    }
}

type Recovers = grade!(on_ok(Read = between(1, 2)), on_err(Read = exactly(2)));

fn recovers<R: HasStore>()
-> Effect<impl Computation<R, Output = u32, Error = u8, Grade = Recovers>> {
    single().or_else(|_| single()).check_grade()
}

#[effect]
#[requires(Store)]
#[effects(Read = exactly(1))]
async fn single() -> Result<u32, u8> {
    env.store().read().await
}

/// Labels are ordinary types, even if they are called like the groups.
#[allow(non_camel_case_types)]
struct on_ok;

#[effect]
#[effects(on_ok = exactly(0))]
async fn label_with_the_name_of_a_group() -> Result<(), u8> {
    Ok(())
}

fn main() {
    let _ = nothing::<App>().and_then(|()| three_attributes());
    let _ = every_bound::<App>(true).and_then(|_| qualified());
    let _ = recovers::<App>().and_then(|_| label_with_the_name_of_a_group());
    let _ = declared_by_a_macro::<App>().and_then(|_| if_let());
    let _ = constants::constant::<App>();
}

#[derive(Environment)]
struct App {
    #[provides(Store)]
    store: (),
}

impl Store for () {
    async fn read(&self) -> Result<u32, u8> {
        Ok(1)
    }

    async fn write(&self, _: u32) -> Result<(), u8> {
        Ok(())
    }
}
