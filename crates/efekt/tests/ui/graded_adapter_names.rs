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

/// Traits that seem to do the same. One has the right methods, but not for the iterator of a slice.
mod traits {
    use std::iter::{Skip, Take};
    use std::slice::Iter;

    pub trait ByValue: Iterator<Item = Self> + Sized {
        fn take(self, count: usize) -> Take<Self> {
            Iterator::take(self, count)
        }
        fn skip(self, count: usize) -> Skip<Self> {
            Iterator::skip(self, count)
        }
    }

    impl<I: Iterator<Item = I>> ByValue for I {}

    pub trait ByReference: Sized {
        fn take(&self, count: usize) -> Take<Self>;
        fn skip(&self, count: usize) -> Skip<Self>;
    }

    impl<T> ByReference for Iter<'_, T> {
        fn take(&self, _: usize) -> Take<Self> {
            self.clone().take(usize::MAX)
        }
        fn skip(&self, _: usize) -> Skip<Self> {
            self.clone().skip(0)
        }
    }
}

mod with_two_traits {
    #![no_implicit_prelude]

    use ::efekt::effect;
    use ::std::result::Result::{self, Ok};
    use ::std::string::String;

    use super::traits::{ByReference, ByValue};
    use super::{HasStore, Read, Store};

    #[effect]
    #[requires(Store)]
    #[effects(Read = at_most(10))]
    async fn limited_by_a_number(ids: &[u64]) -> Result<(), String> {
        for id in ids.iter().take(10) {
            env.store().read(id).await?;
        }
        Ok(())
    }

    #[effect]
    #[requires(Store)]
    #[effects(Read = at_most(ids.len()))]
    async fn limited_by_the_length(ids: &[u64]) -> Result<(), String> {
        for id in ids.iter().take(1) {
            env.store().read(id).await?;
        }
        for id in ids.iter().skip(1) {
            env.store().read(id).await?;
        }
        Ok(())
    }
}

fn main() {}
