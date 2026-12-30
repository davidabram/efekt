use efekt::Effect;

struct Config;

fn main() {
    let program = Effect::from_env(async |_: &Config| Ok::<_, ()>(1));
    let _ = program.provide("config").run();
}
