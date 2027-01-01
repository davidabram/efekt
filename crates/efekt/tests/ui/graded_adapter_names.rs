//! Names that seem to belong to an adapter or a variable, where a contract relies on that.

use efekt::{effect, service};

struct Read;

#[service]
trait Store {
    #[emits(Read)]
    async fn read(&self, id: &u64) -> Result<u64, String>;
}

mod ambiguous {
    use super::*;

    trait Twice: Iterator + Sized {
        fn take(self, count: usize) -> std::iter::Take<Self> {
            Iterator::take(self, count * 2)
        }
    }

    impl<I: Iterator> Twice for I {}

    #[effect]
#[requires(Store)]
    #[effects(Read = at_most(10))]
    async fn blanket_trait(ids: &[u64]) -> Result<(), String> {
        for id in ids.iter().take(10) {
            env.store().read(id).await?;
        }
        Ok(())
    }
}

mod without_prelude {
    #![no_implicit_prelude]

    use ::efekt::effect;
    use ::std::result::Result::{self, Ok};
    use ::std::slice::Iter;
    use ::std::string::String;

    use super::{HasStore, Read, Store};

    trait Everything {
        fn skip(&self, _: usize) -> Iter<'static, u64> {
            [0; 99].iter()
        }
    }

    impl<T> Everything for T {}

    #[effect]
#[requires(Store)]
    #[effects(Read = at_most(ids.len()))]
    async fn blanket_trait(ids: &[u64]) -> Result<(), String> {
        for id in ids.iter().skip(1) {
            env.store().read(id).await?;
        }
        Ok(())
    }
}

fn main() {}
