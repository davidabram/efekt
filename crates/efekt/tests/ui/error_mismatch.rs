use efekt::Effect;

struct DatabaseError;
struct MailerError;

fn load<R>() -> Effect<impl AsyncFnOnce(&R) -> Result<u32, DatabaseError>> {
    Effect::succeed(1)
}

fn send<R>(_: u32) -> Effect<impl AsyncFnOnce(&R) -> Result<(), MailerError>> {
    Effect::succeed(())
}

fn main() {
    let _ = load().and_then(send).run();
}
