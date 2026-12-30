//! Numbers that no macro writes.

use efekt::grade::{AtMost, Occurs, Times};
use efekt::{effect, service};

struct Read;

#[service]
trait Database {
    #[emits(Read = 9)]
    async fn read(&self) -> Result<u32, ()>;
}

type Nothing = (Occurs<Read, AtMost<Times<0, Times<0>>>>, ());

#[effect]
#[requires(Database)]
#[effects(Read = at_most(9))]
async fn read() -> Result<u32, ()> {
    env.database().read().await
}

#[effect]
#[requires(Database)]
#[effects(Read = at_most(10))]
async fn eighteen_times() -> Result<u32, ()> {
    Ok(
        read().check_grade::<_, Nothing, _>().await?
            + read().check_grade::<_, Nothing, _>().await?,
    )
}

fn main() {}
