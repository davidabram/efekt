use std::pin::Pin;
use std::sync::MutexGuard;

use efekt::service;

#[service(send)]
trait Undeclared {
    fn clear(&mut self);

    async fn reset(&mut self) {
        self.clear();
    }

    async fn reset_typed(self: &mut Self) -> Result<(), String> {
        self.clear();
        Ok(())
    }

    async fn reset_pinned(mut self: Pin<&mut Self>)
    where
        Self: Unpin,
    {
        self.clear();
    }
}

#[service(send)]
trait Declared {
    fn clear(&mut self);

    async fn reset(&mut self)
    where
        Self: Send,
    {
        self.clear();
    }
}

struct SyncOnly(MutexGuard<'static, ()>);

impl Declared for SyncOnly {
    fn clear(&mut self) {}
}

fn reset(service: &mut SyncOnly) {
    let _ = service.reset();
}

fn main() {}
