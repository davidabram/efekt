//! A function that repeats the contract of another crate, but passes only a part of its argument on.

use efekt::grade::{Argument, AtMost, Depends, Each, Exactly, Linear, Occurs, OnOutcome, Times};
use efekt::{Computation, Effect, effect};
use records::{Database, Error, HasDatabase, Read, User, load_users};

type ForEach = Linear<Times<0>, Each<Argument<0>, Times<1>>>;
type Loads = (Occurs<Read<User>, OnOutcome<Exactly<ForEach>, AtMost<ForEach>>>, ());

fn load_others<'a, R: HasDatabase>(
    ids: &'a [u64],
) -> Effect<impl Computation<R, Output = Vec<User>, Error = Error, Grade = Depends<(&'a [u64],), Loads>>>
{
    load_users(&ids[1..])
}

#[effect]
#[requires(Database)]
#[effects(on_ok(Read<User> = exactly(ids.len())), on_err(Read<User> = at_most(ids.len())))]
async fn too_few(ids: &[u64]) -> Result<Vec<User>, Error> {
    load_others(ids).await
}

fn main() {}
