//! Declares every supported form of an effectful function without causing a warning.

#![deny(warnings, missing_docs, unreachable_pub, clippy::pedantic)]

use std::convert::Infallible;
use std::fmt::Display;
use std::marker::PhantomData;

use efekt::{Effect, effect};
use pollster::block_on;

/// Functions in a nested module.
pub mod nested {
    use super::*;

    /// Returns its argument.
    #[effect]
    #[must_use = "an effect does nothing by itself"]
    #[inline]
    pub async fn identity<T>(value: T) -> Result<T, Infallible> {
        Ok(value)
    }

    #[effect]
    pub(super) async fn longest<'a, const N: usize>(
        names: [&'a str; N],
    ) -> Result<Option<&'a str>, Infallible>
    where
        [&'a str; N]: Sized,
    {
        Ok(names.into_iter().max_by_key(|name| name.len()))
    }
}

mod aliased {
    use efekt::effect;

    type Result<T, E = &'static str> = core::result::Result<T, E>;

    #[effect]
    pub(super) async fn aliased(fail: bool) -> Result<u64> {
        if fail { Err("failed") } else { Ok(1) }
    }

    #[effect]
    pub(super) async fn replaced() -> Result<u64, u8> {
        Err(1)
    }
}

struct Counter;

impl Counter {
    #[effect]
    async fn count(counter: Self) -> Result<(Self, u32), Infallible> {
        Ok((counter, 1))
    }
}

#[rustfmt::skip]
#[effect]
async fn on_a_single_line() -> Result<u64, ()> { Ok(42) }

#[rustfmt::skip]
#[effect]
async fn returns(early: bool) -> core::result::Result<u64, ()> { if early { return Ok(1); } return Ok(2); }

#[effect]
async fn never_returns() -> std::result::Result<u64, ()> {
    unimplemented!()
}

#[effect]
async fn fails() -> Result<Infallible, &'static str> {
    Err("failed")
}

#[effect]
async fn opaque(value: impl Display) -> Result<impl Display, ()> {
    std::future::ready(()).await;
    Ok(format!("<{value}>"))
}

#[effect]
async fn unused(_name: String, #[allow(unused_variables)] id: u64) -> Result<(), ()> {
    Ok(())
}

#[effect]
async fn conditional(
    #[cfg(any())] missing: DoesNotExist,
    #[cfg(all())] number: u64,
) -> Result<u64, ()> {
    Ok(number)
}

#[effect]
#[cfg(any())]
async fn disabled() -> Result<DoesNotExist, ()> {
    missing()
}

#[effect]
async fn patterns(mut a: u64, (b, _): (u64, u64), _: u64) -> Result<u64, ()> {
    a += b;
    Ok(a)
}

#[effect(env = "context")]
async fn named(env: u64) -> Result<u64, ()> {
    Ok(env)
}

#[effect(env = "context: R")]
async fn typed<R: Display>(_marker: PhantomData<R>) -> Result<String, ()> {
    Ok(context.to_string())
}

macro_rules! declare {
    ($name:ident, $output:ty) => {
        #[effect]
        async fn $name(value: $output) -> Result<$output, ()> {
            Ok(value)
        }
    };
}

declare!(declared, u64);

fn main() {
    let Ok(value) = block_on(nested::identity(7).run());
    assert_eq!(value, 7);
    let Ok(name) = block_on(nested::longest(["a", "bc"]).run());
    assert_eq!(name, Some("bc"));
    assert!(matches!(
        block_on(Counter::count(Counter).run()),
        Ok((Counter, 1)),
    ));
    assert_eq!(block_on(on_a_single_line().run()), Ok(42));
    assert_eq!(block_on(returns(true).run()), Ok(1));
    assert_eq!(block_on(returns(false).run()), Ok(2));
    let _: Effect<_> = never_returns().zip::<(), _>(Effect::succeed(1));
    assert_eq!(block_on(fails().run()), Err("failed"));
    assert_eq!(block_on(opaque(1).run()).unwrap().to_string(), "<1>");
    assert_eq!(block_on(unused(String::new(), 1).run()), Ok(()));
    assert_eq!(block_on(conditional(1).run()), Ok(1));
    assert_eq!(block_on(patterns(1, (2, 3), 4).run()), Ok(3));
    assert_eq!(block_on(named(1).run()), Ok(1));
    assert_eq!(
        block_on(typed(PhantomData).run_with(&"environment")),
        Ok("environment".to_owned()),
    );
    assert_eq!(block_on(declared(1).run()), Ok(1));
    assert_eq!(block_on(aliased::aliased(false).run()), Ok(1));
    assert_eq!(block_on(aliased::aliased(true).run()), Err("failed"));
    assert_eq!(block_on(aliased::replaced().run()), Err(1));
}
