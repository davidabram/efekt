//! Lists that are no `Vec`, or whose length can change.

use efekt::{effect, service};

struct Read;

#[service]
trait Store {
    #[emits(Read)]
    async fn read(&self, id: &u64) -> Result<u64, String>;
}

mod fake {
    pub struct Vec<T>(pub std::vec::Vec<T>);

    impl<T> Vec<T> {
        pub fn is_empty(&self) -> bool {
            false
        }

        pub fn len(&self) -> usize {
            self.0.len()
        }
    }
}

#[effect]
#[requires(Store)]
#[effects(Read = at_most(ids.len()))]
async fn another_type(ids: &fake::Vec<u64>) -> Result<(), String> {
    if ids.is_empty() {
        return Ok(());
    }
    env.store().read(&0).await?;
    Ok(())
}

mod methods {
    pub trait Twice {
        fn iter(&self) -> std::slice::Iter<'_, u64>;
    }

    impl Twice for Vec<u64> {
        fn iter(&self) -> std::slice::Iter<'_, u64> {
            [0; 8].iter()
        }
    }
}

#[effect]
#[requires(Store)]
#[effects(Read = exactly(ids.len()))]
async fn another_method(ids: &Vec<u64>) -> Result<(), String> {
    {
        use methods::Twice as _;
        for id in ids.iter() {
            let _ = env.store().read(id).await;
        }
    }
    Ok(())
}

#[effect]
#[requires(Store)]
#[effects(Read = at_most(ids.len()))]
async fn extended(ids: Vec<u64>) -> Result<(), String> {
    let mut ids = ids;
    ids.push(0);
    for id in &ids {
        env.store().read(id).await?;
    }
    Ok(())
}

#[effect]
#[requires(Store)]
#[effects(Read = at_most(ids.len()))]
async fn mutable(mut ids: Vec<u64>) -> Result<(), String> {
    ids.push(0);
    Ok(())
}

#[effect]
#[requires(Store)]
#[effects(Read = at_most(ids.len()))]
async fn another_vector(ids: &Vec<u64>, others: &Vec<u64>) -> Result<(), String> {
    let _ = ids;
    for id in others {
        env.store().read(id).await?;
    }
    Ok(())
}

fn main() {}
