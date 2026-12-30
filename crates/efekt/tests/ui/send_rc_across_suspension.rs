use std::rc::Rc;

use efekt::Effect;

fn spawn(_: impl Future + Send + 'static) {}

fn main() {
    let program = Effect::from_async(async || {
        let value = Rc::new(1);
        std::future::ready(()).await;
        Ok::<_, ()>(*value)
    });
    spawn(program.run());
}
