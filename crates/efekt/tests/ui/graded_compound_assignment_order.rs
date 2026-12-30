//! The compiler evaluates the right operand of `a[b] += c` first if the operator is a primitive one.
//!
//! Each function violates its contract if `skip` is true.

use efekt::{effect, service};

pub struct Read;

#[service]
pub trait Database {
    #[emits(Read)]
    async fn read(&self) -> Result<u32, ()>;
}

#[effect]
#[requires(Database)]
#[effects(Read = at_most(1))]
pub async fn reads_twice_instead_of_at_most_once(skip: bool) -> Result<u32, ()> {
    let mut a = [0_u32];
    'end: {
        a[if skip { break 'end } else { 0 }] += env.database().read().await?;
        return Ok(a[0]);
    }
    env.database().read().await
}

#[effect]
#[requires(Database)]
#[effects(Read = exactly(1))]
pub async fn reads_twice_instead_of_once(skip: bool) -> Result<u32, ()> {
    let mut a = [0_u32];
    'end: {
        a[if skip { break 'end } else { 0 }] += env.database().read().await?;
        return Ok(a[0]);
    }
    env.database().read().await
}

#[effect]
#[requires(Database)]
#[effects(Read = exactly(1))]
pub async fn does_not_read(skip: bool) -> Result<u32, ()> {
    let mut a = [0_u32; 2];
    'end: {
        a[env.database().read().await? as usize] += if skip { break 'end } else { 1 };
    }
    Ok(a[0])
}

#[effect]
#[requires(Database)]
#[effects()]
pub async fn reads_before_a_panic() -> Result<(), ()> {
    let mut a = [0_u32];
    a[panic!() as usize] += env.database().read().await?;
    Ok(())
}

fn main() {}
