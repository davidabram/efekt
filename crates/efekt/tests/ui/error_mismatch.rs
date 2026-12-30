use efekt::{Computation, Effect};

struct DatabaseError;
struct MailerError;

fn load<R>() -> Effect<impl Computation<R, Output = u32, Error = DatabaseError>> {
    Effect::succeed(1)
}

fn send<R>(_: u32) -> Effect<impl Computation<R, Output = (), Error = MailerError>> {
    Effect::succeed(())
}

fn main() {
    let _ = load().and_then(send).run();
}
