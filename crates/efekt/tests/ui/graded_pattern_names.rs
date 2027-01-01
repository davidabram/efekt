//! Names in patterns that are constants, where a contract relies on variables.
#![allow(non_upper_case_globals)]

use efekt::{effect, service};

struct Read;

#[service]
trait Store {
    #[emits(Read)]
    async fn read(&self, id: &u64) -> Result<u64, String>;
}

const first: u64 = 7;
const count: usize = 3;

#[effect]
#[requires(Store)]
#[effects(Read = exactly(ids.len()))]
async fn element(ids: &[u64]) -> Result<(), String> {
    match ids {
        [first, ..] => {
            for id in ids {
                let _ = env.store().read(id).await;
            }
        }
        _ => {}
    }
    Ok(())
}

#[effect]
#[requires(Store)]
#[effects(Read = exactly(ids.len()))]
async fn length(ids: &[u64]) -> Result<(), String> {
    match ids.len() {
        0 => {}
        count => {
            for id in ids {
                let _ = env.store().read(id).await;
            }
        }
        _ => {}
    }
    Ok(())
}

fn main() {}
