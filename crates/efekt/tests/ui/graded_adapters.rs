//! Functions whose loops visit another number of elements than their contracts say.

use efekt::{effect, service};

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
#[effects(Read = at_most(9))]
async fn page_is_too_long(ids: &[u64]) -> Result<(), String> {
    for id in ids.iter().take(10) {
        env.store().read(id).await?;
    }
    Ok(())
}

#[effect]
#[requires(Store)]
#[effects(Read = at_most(19))]
async fn second_page_is_too_long(ids: &[u64]) -> Result<(), String> {
    for id in ids.iter().skip(10).take(20) {
        env.store().read(id).await?;
    }
    Ok(())
}

#[effect]
#[requires(Store)]
#[effects(Read = exactly(10))]
async fn page_can_be_shorter(ids: &[u64]) -> Result<(), String> {
    for id in ids.iter().take(10) {
        let _ = env.store().read(id).await;
    }
    Ok(())
}

#[effect]
#[requires(Store)]
#[effects(Read = exactly(ids.len()))]
async fn gap(ids: &[u64]) -> Result<(), String> {
    for id in ids.iter().take(5) {
        let _ = env.store().read(id).await;
    }
    for id in ids.iter().skip(6) {
        let _ = env.store().read(id).await;
    }
    Ok(())
}

#[effect]
#[requires(Store)]
#[effects(Read = exactly(ids.len()))]
async fn overlap(ids: &[u64]) -> Result<(), String> {
    for id in ids.iter().take(5) {
        let _ = env.store().read(id).await;
    }
    for id in ids.iter().skip(4) {
        let _ = env.store().read(id).await;
    }
    Ok(())
}

#[effect]
#[requires(Store)]
#[effects(Read = exactly(ids.len()))]
async fn other_order(ids: &[u64]) -> Result<(), String> {
    for id in ids.iter().take(8).skip(3) {
        let _ = env.store().read(id).await;
    }
    for id in ids.iter().take(3) {
        let _ = env.store().read(id).await;
    }
    for id in ids.iter().skip(3).take(8).skip(3) {
        let _ = env.store().read(id).await;
    }
    Ok(())
}

#[effect]
#[requires(Store)]
#[effects(Read = exactly(ids.len()))]
async fn some_are_left_out(ids: &[u64]) -> Result<(), String> {
    for id in ids.iter().filter(|id| **id > 0) {
        let _ = env.store().read(id).await;
    }
    Ok(())
}

#[effect]
#[requires(Store)]
#[effects(Read = at_most(10))]
async fn unknown_number(ids: &[u64], limit: usize) -> Result<(), String> {
    for id in ids.iter().take(limit) {
        env.store().read(id).await?;
    }
    Ok(())
}

#[effect]
#[requires(Store)]
#[effects(Read = at_most(4))]
async fn rest_of_an_iterator(ids: &[u64]) -> Result<(), String> {
    let mut ids = ids.iter();
    for id in ids.by_ref().take(4) {
        env.store().read(id).await?;
    }
    for id in ids {
        env.store().read(id).await?;
    }
    Ok(())
}

struct Ids;

impl Ids {
    fn take(self, count: usize) -> std::vec::IntoIter<u64> {
        vec![0; count * 2].into_iter()
    }
}

#[effect]
#[requires(Store)]
#[effects(Read = at_most(10))]
async fn own_method(ids: Ids) -> Result<(), String> {
    for id in ids.take(10) {
        env.store().read(&id).await?;
    }
    Ok(())
}

mod without_prelude {
    #![no_implicit_prelude]

    use ::efekt::effect;
    use ::std::iter::Take;
    use ::std::result::Result::{self, Ok};
    use ::std::slice::Iter;
    use ::std::string::String;

    use super::{HasStore, Read, Store};

    trait Twice {
        fn take(&self, count: usize) -> Self::Output;
        type Output;
    }

    impl<'a> Twice for Iter<'a, u64> {
        type Output = Take<Iter<'a, u64>>;

        fn take(&self, count: usize) -> Take<Iter<'a, u64>> {
            let ids = ::std::clone::Clone::clone(self);
            ::std::iter::Iterator::take(ids, count * 2)
        }
    }

    #[effect]
#[requires(Store)]
    #[effects(Read = at_most(10))]
    async fn own_trait(ids: &[u64]) -> Result<(), String> {
        for id in ids.iter().take(10) {
            env.store().read(id).await?;
        }
        Ok(())
    }
}

#[effect]
#[requires(Store)]
#[effects(Read = exactly(ids.len() + others.len()))]
async fn too_many_cases(ids: &[u64], others: &[u64]) -> Result<(), String> {
    for id in ids.iter().take(10).skip(7).take(1) {
        let _ = env.store().read(id).await;
    }
    for id in ids.iter().skip(20).take(20).skip(7) {
        let _ = env.store().read(id).await;
    }
    for id in others.iter().skip(20).take(20) {
        let _ = env.store().read(id).await;
    }
    for id in others.iter().skip(60) {
        let _ = env.store().read(id).await;
    }
    Ok(())
}

#[effect]
#[requires(Store)]
#[effects(Read = exactly(ids.len()))]
async fn pages_of_a_filter(ids: &[u64]) -> Result<(), String> {
    for id in ids.iter().filter(|id| **id > 0).take(5) {
        let _ = env.store().read(id).await;
    }
    for id in ids.iter().filter(|id| **id > 0).skip(5) {
        let _ = env.store().read(id).await;
    }
    Ok(())
}

fn main() {}
