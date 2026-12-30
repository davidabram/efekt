//! Names required services in every supported way without causing a warning.

#![deny(warnings, missing_docs, unreachable_pub)]

use efekt::{Computation, Effect, Environment, effect, service};
use pollster::block_on;

/// Declares services away from the functions that require them.
pub mod domain {
    use efekt::service;

    /// Tells the time.
    #[service(send, accessor = "time")]
    pub trait Clock {
        /// Returns the current time.
        async fn now(&self) -> Result<u64, String>;
    }

    /// Names things.
    #[service]
    pub trait Label {
        /// Returns the label.
        fn label(&self) -> &str;
    }
}

#[service]
trait Counter {
    fn next(&self) -> u64;
}

/// Uses names that were imported.
pub mod imported {
    use efekt::effect;

    use super::domain::{Clock, HasClock};

    /// Returns the current time.
    #[effect]
    #[requires(Clock)]
    pub async fn now() -> Result<u64, String> {
        env.time().now().await
    }
}

/// Uses names that were renamed.
pub mod renamed {
    use efekt::effect;

    use super::domain::{Clock as Timer, HasClock as HasTimer, HasLabel, Label};

    /// Returns the current time.
    #[effect]
    #[requires(Timer, Label)]
    pub async fn now() -> Result<(String, u64), String> {
        Ok((env.label().label().to_owned(), env.time().now().await?))
    }
}

/// Requires a service by its path.
#[effect]
#[requires(domain::Clock, crate::domain::Label)]
#[requires(self::Counter)]
pub async fn describe(prefix: &str) -> Result<String, String> {
    let label = env.label().label();
    let number = env.counter().next();
    let now = env.time().now().await?;
    Ok(format!("{prefix} {label} {number} {now}"))
}

#[effect(env = "context")]
#[requires(Counter)]
async fn named(env: u64) -> Result<u64, String> {
    Ok(context.counter().next() + env)
}

#[effect(env = "context: R")]
#[requires(Counter)]
async fn typed<T, R>(value: T) -> Result<(T, u64), String>
where
    T: Copy,
    R: domain::HasClock,
{
    let now = domain::Clock::now(context.time()).await?;
    Ok((value, context.counter().next() + now))
}

#[effect]
#[requires(Counter)]
#[expect(clippy::unused_async)]
async fn unused() -> Result<(), String> {
    Ok(())
}

#[effect]
#[cfg_attr(all(), requires(Counter))]
#[cfg_attr(any(), requires(Missing))]
async fn conditional() -> Result<u64, String> {
    #[cfg(any())]
    env.missing();
    Ok(env.counter().next())
}

fn handwritten<R: HasCounter>() -> Effect<impl Computation<R, Output = u64, Error = String>> {
    Effect::from_env(async |env: &R| Ok(env.counter().next()))
}

impl domain::Clock for u64 {
    async fn now(&self) -> Result<u64, String> {
        Ok(*self)
    }
}

impl domain::Label for &str {
    fn label(&self) -> &str {
        self
    }
}

impl Counter for u64 {
    fn next(&self) -> u64 {
        self + 1
    }
}

#[derive(Environment)]
struct App {
    #[provides(domain::Clock, Counter)]
    number: u64,
    #[provides(domain::Label)]
    name: &'static str,
}

fn main() {
    let app = App {
        number: 7,
        name: "efekt",
    };
    assert_eq!(block_on(imported::now().run_with(&app)), Ok(7));
    assert_eq!(
        block_on(renamed::now().run_with(&app)),
        Ok(("efekt".to_owned(), 7)),
    );
    assert_eq!(
        block_on(describe(">").run_with(&app)),
        Ok("> efekt 8 7".to_owned()),
    );
    assert_eq!(block_on(named(1).run_with(&app)), Ok(9));
    assert_eq!(block_on(typed('a').run_with(&app)), Ok(('a', 15)));
    assert_eq!(block_on(unused().run_with(&app)), Ok(()));
    assert_eq!(block_on(conditional().run_with(&app)), Ok(8));
    assert_eq!(
        block_on(handwritten().zip(named(1)).provide(app).run()),
        Ok((8, 9)),
    );
}
