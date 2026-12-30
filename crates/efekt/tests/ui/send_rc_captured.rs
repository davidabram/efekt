use std::rc::Rc;

use efekt::Effect;

fn spawn(_: impl Future + Send + 'static) {}

fn main() {
    let value = Rc::new(1);
    spawn(
        Effect::succeed::<_, u32, ()>(1)
            .map(move |other| *value + other)
            .run(),
    );
}
