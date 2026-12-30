use efekt::Effect;

fn main() {
    let program = Effect::from_env(async |name: &String| Ok::<&str, ()>(name.as_str()));
    let _ = program.provide("efekt".to_owned()).run();
}
