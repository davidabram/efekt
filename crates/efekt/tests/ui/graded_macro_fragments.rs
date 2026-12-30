//! The compiler ignores where a fragment of a macro begins and ends if another macro receives it.
//!
//! What the user sees is `(true || false) == (.. == 0)`, which reads.

use efekt::{effect, service};

struct Read;

#[service]
trait Database {
    #[emits(Read)]
    async fn read(&self) -> Result<u32, ()>;
}

macro_rules! compare {
    ($left:expr) => {
        #[effect]
        #[requires(Database)]
        #[effects(Read = exactly(1))]
        async fn compare() -> Result<bool, ()> {
            Ok($left == (env.database().read().await? == 0))
        }
    };
}

compare!(true || false);

fn main() {}
