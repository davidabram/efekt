//! Macros that declare something else under a name that a contract relies on, or that hide a jump.

use efekt::{effect, service};

struct Read;

#[service]
trait Store {
    #[emits(Read)]
    async fn read(&self, id: &u64) -> Result<u64, String>;
}

macro_rules! replace_items {
    ($name:ident) => {
        let $name = &[1, 2, 3, 4, 5];
    };
}

macro_rules! declare {
    ($name:ident = $value:expr) => {
        let $name = $value;
    };
}

#[effect]
#[requires(Store)]
#[effects(Read = exactly(items.len()))]
async fn replaces_a_slice(items: &[u64]) -> Result<(), String> {
    replace_items!(items);
    for item in items {
        let _ = env.store().read(item).await;
    }
    Ok(())
}

#[effect]
#[requires(Store)]
#[effects(Read = exactly(items.len()))]
async fn replaces_a_length(items: &[u64]) -> Result<(), String> {
    let count = items.len();
    declare!(count = 5);
    for _ in 0..count {
        let _ = env.store().read(&1).await;
    }
    Ok(())
}

#[effect]
#[requires(Store)]
#[effects(Read = at_most(items.len()))]
async fn replaces_a_condition(items: &[u64]) -> Result<(), String> {
    let is_needed = !items.is_empty();
    declare!(is_needed = true);
    if is_needed {
        let _ = env.store().read(&1).await;
    }
    Ok(())
}

#[effect]
#[requires(Store)]
#[effects(on_ok(Read = exactly(2)), on_err(Read = exactly(1)))]
async fn replaces_a_result() -> Result<u64, String> {
    let result = env.store().read(&1).await;
    declare!(result = Err::<u64, _>(String::new()));
    if result.is_ok() {
        let _ = env.store().read(&2).await;
    }
    result
}

#[effect(env = "ctx: E")]
#[requires(Store)]
#[effects(Read = exactly(first.len()))]
async fn read_first<'a, E>(first: &'a [u64], _second: &'a [u64]) -> Result<(), String> {
    for item in first {
        let _ = ctx.store().read(item).await;
    }
    Ok(())
}

#[allow(non_snake_case)]
#[effect(env = "ctx: E")]
#[requires(Store)]
#[effects(Read = exactly(first.len()))]
async fn replaces_a_function<'a, E>(first: &'a [u64], second: &'a [u64]) -> Result<(), String> {
    declare!(ReadFirst = |first, second| read_first::<&E>(second, first));
    ReadFirst(first, second).await
}

macro_rules! propagate {
    ($value:expr) => {
        let _ = $value?;
    };
}

macro_rules! next {
    () => {
        continue
    };
}

macro_rules! read {
    ($environment:ident) => {
        $environment.store().read(&1).await
    };
}

#[effect]
#[requires(Store)]
#[effects(Read = exactly(1))]
async fn propagates_in_a_macro(text: &str) -> Result<(), String> {
    propagate!(text.parse::<u64>().map_err(|_| String::new()));
    let _ = env.store().read(&1).await;
    Ok(())
}

#[effect]
#[requires(Store)]
#[effects(Read = exactly(2))]
async fn continues_in_the_value_of_a_macro() -> Result<(), String> {
    for id in 0..2 {
        let _id: u64 = if id == 0 { next!() } else { id };
        let _ = env.store().read(&1).await;
    }
    Ok(())
}

#[effect]
#[requires(Store)]
#[effects(Read = exactly(0))]
async fn reads_in_a_macro() -> Result<(), String> {
    let _ = read!(env);
    Ok(())
}

fn main() {}
