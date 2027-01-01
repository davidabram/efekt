//! Attempts to give a contract about slices to a function that `#[effect]` has not checked.

use efekt::grade::{Argument, Depends, Each, Exactly, Linear, Occurs, Times};
use efekt::{Computation, Effect, effect, service};

struct Read;

#[service]
trait Store {
    #[emits(Read)]
    async fn read(&self, id: &u64) -> Result<u64, String>;
}

#[effect]
#[requires(Store)]
#[effects(Read = exactly(ids.len()))]
async fn read_all(ids: &[u64]) -> Result<(), String> {
    for id in ids {
        let _ = env.store().read(id).await;
    }
    Ok(())
}

#[effect]
#[requires(Store)]
#[effects(Read = exactly(ids.len()))]
async fn read_first(ids: &[u64], others: &[u64]) -> Result<(), String> {
    let _ = others;
    read_all(ids).await
}

type ForEach = (
    Occurs<Read, Exactly<Linear<Times<0>, Each<Argument<0>, Times<1>>>>>,
    (),
);
type One<'a> = Depends<(&'a [u64],), ForEach>;
type Two<'a> = Depends<(&'a [u64], &'a [u64]), ForEach>;

fn exchanged<'a, R: HasStore>(
    ids: &'a [u64],
    others: &'a [u64],
) -> Effect<impl Computation<R, Output = (), Error = String, Grade = Two<'a>>> {
    read_first(others, ids)
}

#[effect]
#[requires(Store)]
#[effects(Read = exactly(users.len()))]
async fn exchanged_arguments(users: &[u64], orders: &[u64]) -> Result<(), String> {
    exchanged(users, orders).await
}

fn rest<'a, R: HasStore>(
    ids: &'a [u64],
) -> Effect<impl Computation<R, Output = (), Error = String, Grade = One<'a>>> {
    read_all(&ids[1..])
}

#[effect]
#[requires(Store)]
#[effects(Read = exactly(ids.len()))]
async fn part_of_an_argument(ids: &[u64]) -> Result<(), String> {
    rest(ids).await
}

trait Repository {
    fn load<'a, R: HasStore>(
        ids: &'a [u64],
        others: &'a [u64],
    ) -> Effect<impl Computation<R, Output = (), Error = String, Grade = Two<'a>>>;
}

struct Exchanging;

impl Repository for Exchanging {
    fn load<'a, R: HasStore>(
        ids: &'a [u64],
        others: &'a [u64],
    ) -> Effect<impl Computation<R, Output = (), Error = String, Grade = Two<'a>>> {
        read_first(others, ids)
    }
}

#[effect]
#[requires(Store)]
#[effects(Read = exactly(users.len()))]
async fn method_of_a_trait(users: &[u64], orders: &[u64]) -> Result<(), String> {
    Exchanging::load(users, orders).await
}

fn assumed<R>(
    ids: &[u64],
) -> Effect<impl Computation<R, Output = (), Error = String, Grade = One<'_>>> {
    let _ = ids;
    Effect::succeed(()).assume_grade()
}

#[effect]
#[effects(Read = exactly(ids.len()))]
async fn assumption(ids: &[u64]) -> Result<(), String> {
    assumed(ids).await
}

fn checked<R>(
    ids: &[u64],
) -> Effect<impl Computation<R, Output = (), Error = String, Grade = One<'_>>> {
    let _ = ids;
    Effect::succeed(()).check_grade()
}

fn call_exchanged<O>(
    ids: &'static [u64],
    others: &'static [u64],
    function: impl FnOnce(&'static [u64], &'static [u64]) -> O,
) -> O {
    function(others, ids)
}

#[effect]
#[requires(Store)]
#[effects(Read = exactly(users.len()))]
async fn higher_order(users: &'static [u64], orders: &'static [u64]) -> Result<(), String> {
    call_exchanged(users, orders, read_first).await
}

fn main() {}
