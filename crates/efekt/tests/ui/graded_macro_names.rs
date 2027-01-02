//! Macros that declare items, or that only look like those of the standard library.

use efekt::{effect, service};

struct Read;

#[service]
trait Store {
    #[emits(Read)]
    async fn read(&self, id: &u64) -> Result<u64, String>;
}

macro_rules! declare_item {
    ($name:ident) => {
        const $name: &[u64] = &[1, 2, 3];
    };
}

#[effect]
#[requires(Store)]
#[effects(Read = exactly(items.len()))]
async fn declares_a_constant_after_the_loop(items: &[u64]) -> Result<(), String> {
    for item in items {
        let _ = env.store().read(item).await;
    }
    declare_item!(items);
    Ok(())
}

mod lookalike {
    macro_rules! assert {
        ($name:ident) => {
            let $name = 5;
        };
    }

    pub(crate) use assert;
}

#[effect]
#[requires(Store)]
#[effects(Read = exactly(items.len()))]
async fn declares_in_a_macro_that_looks_like_an_assertion(items: &[u64]) -> Result<(), String> {
    use lookalike::assert;

    let count = items.len();
    assert!(count);
    for _ in 0..count {
        let _ = env.store().read(&1).await;
    }
    Ok(())
}

fn main() {}
