//! Checks the contracts of functions with parameters even if nothing calls them.

use efekt::{Computation, Effect, effect, grade, service};

struct Read;

#[service]
trait Store {
    #[emits(Read)]
    async fn load(&self, id: u64) -> Result<u64, String>;
}

type ReadOnce = grade!(Read = exactly(1));

#[effect]
#[requires(Store)]
#[effects(Read = at_most(2))]
async fn load_items<I: IntoIterator<Item = u64>>(items: I) -> Result<u64, String> {
    let mut items = items.into_iter();
    for _ in 0..3 {
        let Some(item) = items.next() else { break };
        env.store().load(item).await?;
    }
    Ok(0)
}

/// The number of iterations is a parameter, which a contract cannot mention.
#[effect]
#[requires(Store)]
#[effects(Read = at_most(4))]
async fn load_array<const N: usize>(ids: [u64; N]) -> Result<u64, String> {
    for index in 0..N {
        env.store().load(ids[index]).await?;
    }
    Ok(0)
}

#[effect(env = "env: R")]
#[effects(Read = exactly(2))]
async fn three_times<R, F, C>(create: F) -> Result<u64, String>
where
    R: Clone,
    F: Fn() -> Effect<C>,
    C: Computation<R, Output = u64, Error = String, Grade = ReadOnce>,
{
    for _ in 0..3 {
        let _ = env.provide_to(create()).await;
    }
    Ok(0)
}

fn main() {}
