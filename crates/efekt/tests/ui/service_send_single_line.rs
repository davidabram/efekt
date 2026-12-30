#![deny(warnings)]

use efekt::service;
use pollster::block_on;

#[rustfmt::skip]
#[service(send)]
pub trait Clock: Sized {
    fn time(&self) -> u64;

    async fn literal(&self) -> u64 { 42 }

    async fn text(&self) -> &'static str { "now" }

    async fn expression(&self) -> u64 { self.time() + 1 }

    async fn block(&self) -> u64 { if self.time() > 1 { 1 } else { 0 } }

    async fn awaited(&self) -> u64 { self.literal().await }

    async fn argument(&self, offset: u64) -> u64 { offset }

    async fn pattern(&self, (a, b): (u64, u64), _: u64) -> u64 { a + b }

    async fn borrowed<'a>(&self, name: &'a str) -> &'a str { name }

    async fn owned(self) -> u64 { self.time() }

    async fn unused(self) -> u64 { 42 }

    async fn mutable(&mut self) -> u64 where Self: Send { self.time() }

    async fn result(&self) -> Result<u64, String> { Ok(self.time()) }

    async fn early(&self) -> u64 { return self.time() }

    async fn never(&self) -> u64 { unimplemented!() }

    async fn unit(&self) -> () { () }

    async fn nothing(&self) {}
}

struct FixedClock(u64);

impl Clock for FixedClock {
    fn time(&self) -> u64 {
        self.0
    }
}

fn main() {
    let mut clock = FixedClock(7);
    assert_eq!(block_on(clock.literal()), 42);
    assert_eq!(block_on(clock.text()), "now");
    assert_eq!(block_on(clock.expression()), 8);
    assert_eq!(block_on(clock.block()), 1);
    assert_eq!(block_on(clock.awaited()), 42);
    assert_eq!(block_on(clock.argument(1)), 1);
    assert_eq!(block_on(clock.pattern((1, 2), 3)), 3);
    assert_eq!(block_on(clock.borrowed("name")), "name");
    assert_eq!(block_on(clock.mutable()), 7);
    assert_eq!(block_on(clock.result()), Ok(7));
    assert_eq!(block_on(clock.early()), 7);
    block_on(clock.unit());
    block_on(clock.nothing());
    assert_eq!(block_on(clock.owned()), 7);
    assert_eq!(block_on(FixedClock(7).unused()), 42);
}
