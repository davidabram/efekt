use efekt::Effect;

fn spawn(_: impl Future + Send) {}

fn main() {
    spawn(Effect::succeed::<_, u32, ()>(1).run());
}
