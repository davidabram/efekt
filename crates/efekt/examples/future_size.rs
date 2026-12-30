//! Compares the size of composed effects with a handwritten `async fn`.

use efekt::Effect;

type Payload = [u8; 64];

async fn suspend() {
    std::future::ready(()).await;
}

fn load<R>(payload: Payload) -> Effect<impl AsyncFnOnce(&R) -> Result<u64, ()>> {
    Effect::from_async(async move || {
        suspend().await;
        Ok(u64::from(payload[0]))
    })
}

fn add<R>(value: u64) -> Effect<impl AsyncFnOnce(&R) -> Result<u64, ()>> {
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

    println!(
        "handwritten future:   {:>4} bytes",
        size_of_val(&handwritten(payload))
    );
    println!(
        "load:                 {:>4} bytes",
        size_of_val(&load(payload).run())
    );
    println!(
        "load, add:            {:>4} bytes",
        size_of_val(&load(payload).and_then(add).run())
    );
    println!(
        "load, add, add:       {:>4} bytes",
        size_of_val(&composed().run())
    );
}
