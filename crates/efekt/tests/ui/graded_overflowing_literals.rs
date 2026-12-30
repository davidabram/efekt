//! Allows literals that are too large for their type, which the compiler shortens without an error.
//!
//! These loops do not run as often as their literals say, so their contracts must be rejected.

#![allow(overflowing_literals)]

use efekt::{effect, service};

struct Read;

#[service]
trait Store {
    #[emits(Read)]
    async fn load(&self, id: u8) -> Result<u8, String>;

    #[emits(Read)]
    async fn load_signed(&self, id: i8) -> Result<u8, String>;
}

/// Runs 44 times.
#[effect]
#[requires(Store)]
#[effects(Read = exactly(300))]
async fn too_large() -> Result<(), String> {
    for id in 0..300 {
        let _ = env.store().load(id).await;
    }
    Ok(())
}

/// Never runs, because 256 becomes 0.
#[effect]
#[requires(Store)]
#[effects(Read = exactly(6))]
async fn within_a_calculation() -> Result<(), String> {
    for id in 0..256 - 250 {
        let _ = env.store().load(id).await;
    }
    Ok(())
}

/// Never runs, because -129 becomes 127.
#[effect]
#[requires(Store)]
#[effects(Read = exactly(130))]
async fn too_small() -> Result<(), String> {
    for id in -129..=0 {
        let _ = env.store().load_signed(id).await;
    }
    Ok(())
}

/// The smallest and the greatest number of the type are no problem.
#[effect]
#[requires(Store)]
#[effects(Read = exactly(512))]
async fn as_large_as_possible() -> Result<(), String> {
    for id in 0..=255 {
        let _ = env.store().load(id).await;
    }
    for id in -128..=127 {
        let _ = env.store().load_signed(id).await;
    }
    Ok(())
}

fn main() {}
