use efekt::Effect;

fn load<R>() -> Effect<impl AsyncFnOnce(&R) -> Result<u32, ()>> {
    Effect::succeed(1)
}

fn send<R>(_: String) -> Effect<impl AsyncFnOnce(&R) -> Result<(), ()>> {
    Effect::succeed(())
}

fn main() {
    let _ = load().and_then(|value| send(value)).run();
}
