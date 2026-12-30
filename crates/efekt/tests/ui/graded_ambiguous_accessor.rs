//! Two services whose accessors have the same name.

use efekt::{effect, service};

struct Read;
struct Write;

#[service(accessor = "db")]
trait Primary {
    #[emits(Read)]
    async fn load(&self) -> Result<u32, ()>;
}

#[service(accessor = "db")]
trait Secondary {
    #[emits(Read, Write)]
    async fn load(&self) -> Result<u32, ()>;
}

#[effect]
#[requires(Primary, Secondary)]
#[effects(Read = exactly(1))]
async fn primary_first() -> Result<u32, ()> {
    env.db().load().await
}

#[effect]
#[requires(Secondary, Primary)]
#[effects(Read = exactly(1), Write = exactly(1))]
async fn secondary_first() -> Result<u32, ()> {
    env.db().load().await
}

fn main() {}
