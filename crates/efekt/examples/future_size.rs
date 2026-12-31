//! Compares the size of effects with the size of plain futures.

use efekt::{Computation, Effect, Environment, effect, service};

type Payload = [u8; 64];

async fn suspend() {
    std::future::ready(()).await;
}

fn load<R>(payload: Payload) -> Effect<impl Computation<R, Output = u64, Error = ()>> {
    Effect::from_async(async move || {
        suspend().await;
        Ok(u64::from(payload[0]))
    })
}

fn add<R>(value: u64) -> Effect<impl Computation<R, Output = u64, Error = ()>> {
    Effect::from_async(async move || {
        suspend().await;
        Ok(value + 1)
    })
}

async fn handwritten(payload: Payload) -> Result<u64, ()> {
    suspend().await;
    let value = u64::from(payload[0]);
    suspend().await;
    let value = value + 1;
    suspend().await;
    Ok(value + 1)
}

/// Reads a user.
struct Read;

/// Changes a user.
struct Write;

/// The same four functions, which call each other, written in four ways.
#[service]
trait Users {
    #[emits(Read)]
    async fn find(&self, id: u64) -> Result<u64, ()>;

    #[emits(Write)]
    async fn save(&self, user: u64) -> Result<(), ()>;
}

struct Memory;

impl Users for Memory {
    async fn find(&self, id: u64) -> Result<u64, ()> {
        suspend().await;
        Ok(id)
    }

    async fn save(&self, _: u64) -> Result<(), ()> {
        suspend().await;
        Ok(())
    }
}

#[derive(Environment)]
struct App {
    #[provides(Users)]
    users: Memory,
}

mod plain {
    use super::{App, Users};

    pub async fn load(env: &App, id: u64) -> Result<u64, ()> {
        env.users.find(id).await
    }

    pub async fn update(env: &App, id: u64) -> Result<u64, ()> {
        let user = load(env, id).await? + 1;
        env.users.save(user).await?;
        Ok(user)
    }

    pub async fn update_all(env: &App, ids: &[u64]) -> Result<u64, ()> {
        let mut last = 0;
        for id in ids {
            last = update(env, *id).await?;
        }
        Ok(last)
    }

    /// Keeps the result in a variable while another operation is suspended.
    pub async fn update_later(env: &App, id: u64) -> Result<u64, ()> {
        let user = load(env, id).await;
        env.users.save(id).await?;
        user
    }
}

mod handwritten {
    use super::{Computation, Effect, HasUsers, Users};

    pub fn load<R: HasUsers>(id: u64) -> Effect<impl Computation<R, Output = u64, Error = ()>> {
        Effect::from_env(async move |env: &R| env.users().find(id).await)
    }

    pub fn update<R: HasUsers>(id: u64) -> Effect<impl Computation<R, Output = u64, Error = ()>> {
        Effect::from_env(async move |env: &R| {
            let user = load(id).run_with(env).await? + 1;
            env.users().save(user).await?;
            Ok(user)
        })
    }

    pub fn update_all<R: HasUsers>(
        ids: &[u64],
    ) -> Effect<impl Computation<R, Output = u64, Error = ()>> {
        Effect::from_env(async move |env: &R| {
            let mut last = 0;
            for id in ids {
                last = update(*id).run_with(env).await?;
            }
            Ok(last)
        })
    }

    pub fn update_later<R: HasUsers>(
        id: u64,
    ) -> Effect<impl Computation<R, Output = u64, Error = ()>> {
        Effect::from_env(async move |env: &R| {
            let user = load(id).run_with(env).await;
            env.users().save(id).await?;
            user
        })
    }
}

mod generated {
    use super::{HasUsers, Users, effect};

    #[effect]
    #[requires(Users)]
    pub async fn load(id: u64) -> Result<u64, ()> {
        env.users().find(id).await
    }

    #[effect]
    #[requires(Users)]
    pub async fn update(id: u64) -> Result<u64, ()> {
        let user = load(id).await? + 1;
        env.users().save(user).await?;
        Ok(user)
    }

    #[effect]
    #[requires(Users)]
    pub async fn update_all(ids: &[u64]) -> Result<u64, ()> {
        let mut last = 0;
        for id in ids {
            last = update(*id).await?;
        }
        Ok(last)
    }

    #[effect]
    #[requires(Users)]
    pub async fn update_later(id: u64) -> Result<u64, ()> {
        let user = load(id).await;
        env.users().save(id).await?;
        user
    }
}

mod graded {
    use super::{HasUsers, Read, Users, Write, effect};

    #[effect]
    #[requires(Users)]
    #[effects(Read = exactly(1))]
    pub async fn load(id: u64) -> Result<u64, ()> {
        env.users().find(id).await
    }

    #[effect]
    #[requires(Users)]
    #[effects(Read = exactly(1), Write = at_most(1))]
    pub async fn update(id: u64) -> Result<u64, ()> {
        let user = load(id).await? + 1;
        env.users().save(user).await?;
        Ok(user)
    }

    #[effect]
    #[requires(Users)]
    #[effects(Read = unlimited, Write = unlimited)]
    pub async fn update_all(ids: &[u64]) -> Result<u64, ()> {
        let mut last = 0;
        for id in ids {
            last = update(*id).await?;
        }
        Ok(last)
    }

    #[effect]
    #[requires(Users)]
    #[effects(Read = exactly(1), Write = exactly(1))]
    pub async fn update_later(id: u64) -> Result<u64, ()> {
        let user = load(id).await;
        env.users().save(id).await?;
        user
    }
}

mod by_outcome {
    use super::{HasUsers, Read, Users, Write, effect};

    #[effect]
    #[requires(Users)]
    #[effects(on_ok(Read = exactly(1)), on_err(Read = exactly(1)))]
    pub async fn load(id: u64) -> Result<u64, ()> {
        env.users().find(id).await
    }

    #[effect]
    #[requires(Users)]
    #[effects(
        on_ok(Read = exactly(1), Write = exactly(1)),
        on_err(Read = exactly(1), Write = at_most(1)),
    )]
    pub async fn update(id: u64) -> Result<u64, ()> {
        let user = load(id).await? + 1;
        env.users().save(user).await?;
        Ok(user)
    }

    #[effect]
    #[requires(Users)]
    #[effects(
        on_ok(Read = unlimited, Write = unlimited),
        on_err(Read = at_least(1), Write = unlimited),
    )]
    pub async fn update_all(ids: &[u64]) -> Result<u64, ()> {
        let mut last = 0;
        for id in ids {
            last = update(*id).await?;
        }
        Ok(last)
    }

    #[effect]
    #[requires(Users)]
    #[effects(
        on_ok(Read = exactly(1), Write = exactly(1)),
        on_err(Read = exactly(1), Write = exactly(1)),
    )]
    pub async fn update_later(id: u64) -> Result<u64, ()> {
        let user = load(id).await;
        env.users().save(id).await?;
        user
    }
}

fn main() {
    combinators();
    println!();
    functions();
}

fn combinators() {
    let payload = [1; 64];
    let composed = || load(payload).and_then(add).and_then(add);

    assert_eq!(
        pollster::block_on(composed().run()),
        pollster::block_on(handwritten(payload)),
    );

    println!("{:<16} {:>12} {:>12}", "", "future", "effect");
    println!(
        "{:<16} {:>6} bytes",
        "handwritten",
        size_of_val(&handwritten(payload))
    );
    report("load", load(payload));
    report("load, map", load(payload).map(|value| value + 1));
    report("load, add", load(payload).and_then(add));
    report("load, add, add", composed());
}

fn functions() {
    macro_rules! report {
        ($name:ident, $argument:expr) => {{
            let env = &App { users: Memory };
            let plain = plain::$name(env, $argument);
            let handwritten = handwritten::$name($argument).run_with(env);
            let generated = generated::$name($argument).run_with(env);
            let graded = graded::$name($argument).run_with(env);
            let by_outcome = by_outcome::$name($argument).run_with(env);
            println!(
                "{:<16} {:>6} bytes {:>6} bytes {:>6} bytes {:>6} bytes {:>6} bytes",
                stringify!($name),
                size_of_val(&plain),
                size_of_val(&handwritten),
                size_of_val(&generated),
                size_of_val(&graded),
                size_of_val(&by_outcome),
            );
            let expected = pollster::block_on(plain);
            assert_eq!(pollster::block_on(handwritten), expected);
            assert_eq!(pollster::block_on(generated), expected);
            assert_eq!(pollster::block_on(graded), expected);
            assert_eq!(pollster::block_on(by_outcome), expected);
        }};
    }

    println!(
        "{:<16} {:>12} {:>12} {:>12} {:>12} {:>12}",
        "", "async fn", "from_env", "#[effect]", "#[effects]", "on_ok/on_err"
    );
    report!(load, 1);
    report!(update, 1);
    report!(update_all, &[1, 2]);
    report!(update_later, 1);
}

fn report(name: &str, effect: Effect<impl Computation<()>>) {
    let effect_size = size_of_val(&effect);
    let future_size = size_of_val(&effect.run());
    println!("{name:<16} {future_size:>6} bytes {effect_size:>6} bytes");
}
