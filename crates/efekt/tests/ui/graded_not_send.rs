//! A contract does not change whether an effect is `Send`.

use std::rc::Rc;

use efekt::{Environment, effect, service, untracked};

struct Read;

#[service]
trait Counter {
    #[emits(Read)]
    async fn next(&self) -> Result<u32, String>;
}

struct Local(Rc<u32>);

impl Counter for Local {
    async fn next(&self) -> Result<u32, String> {
        Ok(*self.0)
    }
}

struct Shared(u32);

impl Counter for Shared {
    async fn next(&self) -> Result<u32, String> {
        Ok(self.0)
    }
}

#[derive(Environment)]
struct App<C> {
    #[provides(Counter)]
    counter: C,
}

#[effect]
#[requires(Counter)]
#[effects(Read = exactly(1))]
async fn count() -> Result<u32, String> {
    env.counter().next().await
}

#[effect]
#[effects()]
async fn holds_a_local_value() -> Result<u32, String> {
    let value = Rc::new(1);
    untracked(std::future::ready(())).await;
    Ok(*value)
}

fn assert_send<T: Send>(_: T) {}

fn main() {
    let shared = App { counter: Shared(1) };
    assert_send(count().run_with(&shared));

    let local = App {
        counter: Local(Rc::new(1)),
    };
    assert_send(count().run_with(&local));
    assert_send(holds_a_local_value().run());
}
