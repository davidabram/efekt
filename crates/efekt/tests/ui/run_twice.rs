use efekt::Effect;

fn main() {
    let program = Effect::from_env(async |_: &()| Ok::<_, ()>(1));
    let _ = program.run();
    let _ = program.run();
}
