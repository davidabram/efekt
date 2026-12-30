use efekt::{Computation, Effect};

fn load<R>() -> Effect<impl Computation<R, Output = u32, Error = ()>> {
    Effect::succeed(1)
}

fn send<R>(_: String) -> Effect<impl Computation<R, Output = (), Error = ()>> {
    Effect::succeed(())
}

fn main() {
    let _ = load().and_then(|value| send(value)).run();
}
