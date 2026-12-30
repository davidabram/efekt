//! Compares the size of composed effects with a handwritten `async fn`.

use efekt::{Computation, Effect};

type Payload = [u8; 64];

async fn suspend() {
    std::future::ready(()).await;
}

fn load<R>(payload: Payload) -> Effect<impl Computation<R, Output = u64, Error = ()>> {
    Effect::from_async(async move || {
        suspend().await;
        Ok(u64::from(payload[0]))
    })
}

fn add<R>(value: u64) -> Effect<impl Computation<R, Output = u64, Error = ()>> {
    Effect::from_async(async move || {
        suspend().await;
        Ok(value + 1)
    })
}

async fn handwritten(payload: Payload) -> Result<u64, ()> {
    suspend().await;
    let value = u64::from(payload[0]);
    suspend().await;
    let value = value + 1;
    suspend().await;
    Ok(value + 1)
}

fn main() {
    let payload = [1; 64];
    let composed = || load(payload).and_then(add).and_then(add);

    assert_eq!(
        pollster::block_on(composed().run()),
        pollster::block_on(handwritten(payload)),
    );

    println!("{:<16} {:>12} {:>12}", "", "future", "effect");
    println!(
        "{:<16} {:>6} bytes",
        "handwritten",
        size_of_val(&handwritten(payload))
    );
    report("load", load(payload));
    report("load, map", load(payload).map(|value| value + 1));
    report("load, add", load(payload).and_then(add));
    report("load, add, add", composed());
}

fn report(name: &str, effect: Effect<impl Computation<()>>) {
    let effect_size = size_of_val(&effect);
    let future_size = size_of_val(&effect.run());
    println!("{name:<16} {future_size:>6} bytes {effect_size:>6} bytes");
}
