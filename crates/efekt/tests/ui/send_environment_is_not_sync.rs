use std::cell::Cell;

use efekt::Effect;

fn spawn(_: impl Future + Send + 'static) {}

fn main() {
    let program = Effect::from_env(async |env: &Cell<u32>| Ok::<_, ()>(env.get()));
    spawn(program.provide(Cell::new(1)).run());
}
