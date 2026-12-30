use std::rc::Rc;
use std::sync::MutexGuard;

use efekt::service;

#[service(send)]
trait Consume: Sized {
    async fn consume(self) {}

    async fn consume_shared(self: Rc<Self>) {}
}

struct SyncOnly(MutexGuard<'static, ()>);

impl Consume for SyncOnly {}

fn consume(service: SyncOnly) {
    let _ = service.consume();
}

fn main() {}
