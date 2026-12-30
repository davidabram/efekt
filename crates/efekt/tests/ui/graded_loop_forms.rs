//! Declares loops in every form, none of which may cause an error or a warning.

#![deny(warnings, clippy::pedantic)]

use efekt::{Environment, effect, service};
use pollster::block_on;

struct Read;

const START: u32 = 1;
#[allow(non_upper_case_globals)]
const lower: i64 = -3;
const SIZES: [usize; 2] = [2, 3];
static LIMIT: u16 = 3;
static mut MUTABLE: u32 = 2;

struct Settings;

impl Settings {
    const RETRIES: usize = 3;
}

trait Retry {
    const TIMES: u8;
}

impl Retry for Settings {
    const TIMES: u8 = 2;
}

#[service]
trait Store {
    #[emits(Read)]
    async fn load(&self, id: u64) -> u64;
}

macro_rules! repeat {
    ($count:expr, $body:block) => {
        for _ in 0..$count $body
    };
}

macro_rules! function {
    ($name:ident, $times:literal, $limit:ident) => {
        #[effect]
        #[requires(Store)]
        #[effects(Read = exactly($times))]
        async fn $name() -> Result<u64, String> {
            let mut sum = 0;
            for id in 0..$limit {
                sum += env.store().load(u64::from(id)).await;
            }
            Ok(sum)
        }
    };
}

function!(from_a_constant, 1, START);
function!(from_a_static, 3, LIMIT);

/// The type of the variable follows from its use, as without a contract.
#[effect]
#[requires(Store)]
#[effects(Read = exactly(18))]
async fn inferred(values: &[u64; 4]) -> Result<u64, String> {
    let mut sum = 0;
    for index in 0..4 {
        sum += env.store().load(values[index]).await;
    }
    for id in 0..4 {
        sum += env.store().load(id).await;
    }
    for id in (0..=3).rev().take(0) {
        sum += id;
    }
    for id in lower..=2 {
        sum += env.store().load(id.unsigned_abs()).await;
    }
    for id in [1_u8, 2, 3, 4] {
        sum += env.store().load(id.into()).await;
    }
    Ok(sum)
}

#[effect]
#[requires(Store)]
#[effects(Read = exactly(10))]
async fn associated() -> Result<u64, String> {
    let mut sum = 0;
    for _ in 0..Settings::RETRIES {
        sum += env.store().load(1).await;
    }
    for _ in 1..=Settings::TIMES {
        sum += env.store().load(1).await;
    }
    for _ in 0..(START as usize + Settings::RETRIES + 1) {
        sum += env.store().load(1).await;
    }
    Ok(sum)
}

/// These lengths are unknown, but the loops are correct.
#[effect]
#[requires(Store)]
#[effects(Read = unlimited)]
async fn unknown<T: Retry, const N: usize>(_: T, start: u64, ids: [u64; N]) -> Result<u64, String> {
    let mut sum = 0;
    for _ in 0..T::TIMES {
        sum += env.store().load(1).await;
    }
    for _ in 0..<T as Retry>::TIMES {
        sum += env.store().load(1).await;
    }
    for _ in 0..<Settings as Retry>::TIMES {
        sum += env.store().load(1).await;
    }
    for index in 0..N {
        sum += env.store().load(ids[index]).await;
    }
    for _ in 0..SIZES[0] {
        sum += env.store().load(1).await;
    }
    for id in start..5 {
        sum += env.store().load(id).await;
    }
    for id in (0..5).step_by(2) {
        sum += env.store().load(id).await;
    }
    for _ in 'a'..='c' {
        sum += env.store().load(1).await;
    }
    for id in 0.. {
        if env.store().load(id).await > 0 {
            break;
        }
    }
    for id in ids {
        sum += env.store().load(id).await;
    }
    for id in &[1, 2] {
        sum += env.store().load(*id).await;
    }
    if let limit @ 1.. = sum {
        for _ in 0..limit {
            sum += env.store().load(1).await;
        }
    }
    let closure = |limit: u64| limit + 1;
    for _ in 0..closure(1) {
        sum += env.store().load(1).await;
    }
    #[allow(unsafe_code)]
    unsafe {
        for _ in 0..MUTABLE {
            sum += env.store().load(1).await;
        }
    }
    Ok(sum)
}

#[effect]
#[requires(Store)]
#[effects(Read = exactly(3))]
async fn quiet() -> Result<u64, String> {
    let mut sum = 0;
    for id in 0..3 {
        sum += id;
    }
    repeat!(3, { sum += 1 });
    for id in 0..START + 2 {
        #[cfg(any())]
        let _ = env.store().load(1).await;
        #[cfg(all())]
        let _ = env.store().load(id.into()).await;
    }
    #[cfg(any())]
    for id in 0..START + 2 {
        let _ = env.store().load(id.into()).await;
        #[cfg(all())]
        if id > 1 {
            continue;
        }
    }
    Ok(sum)
}

struct Memory;

impl Store for Memory {
    async fn load(&self, _: u64) -> u64 {
        1
    }
}

#[derive(Environment)]
struct App {
    #[provides(Store)]
    store: Memory,
}

fn main() {
    let app = App { store: Memory };
    assert_eq!(block_on(from_a_constant().run_with(&app)), Ok(1));
    assert_eq!(block_on(from_a_static().run_with(&app)), Ok(3));
    assert_eq!(block_on(inferred(&[1; 4]).run_with(&app)), Ok(18));
    assert_eq!(block_on(associated().run_with(&app)), Ok(10));
    assert_eq!(block_on(quiet().run_with(&app)), Ok(6));
    let result = block_on(unknown(Settings, 4, [1; 3]).run_with(&app));
    assert_eq!(result, Ok(50));
}
