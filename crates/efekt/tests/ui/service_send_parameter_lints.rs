#![deny(warnings)]

use efekt::service;
use pollster::block_on;

#[service(send)]
trait Store {
    async fn unused(&self, #[allow(unused_variables)] key: u64) {}

    async fn expected_unused(&self, #[expect(unused_variables)] key: u64) {}

    async fn mutable(&self, #[allow(unused_mut)] mut key: u64) -> u64 {
        key
    }

    async fn expected_mutable(&self, #[expect(unused_mut)] mut key: u64) -> u64 {
        key
    }

    async fn named(&self, #[allow(non_snake_case)] Key: u64) -> u64 {
        Key
    }

    async fn pattern(&self, #[allow(unused_variables)] (a, b): (u64, u64)) -> u64 {
        a
    }

    async fn expected_name(&self, #[expect(non_snake_case)] Key: u64) -> u64 {
        Key
    }

    async fn conditional(
        &self,
        #[cfg_attr(all(), allow(unused_variables))] first: u64,
        #[cfg_attr(all(), expect(unused_variables, reason = "it is a test"))] second: u64,
        #[cfg(any())]
        #[allow(unused_variables)]
        absent: u64,
    ) {
    }

    async fn receiver(#[cfg_attr(all(), expect(unused_mut))] mut self)
    where
        Self: Sized,
    {
    }
}

struct Memory;

impl Store for Memory {}

fn main() {
    block_on(Memory.unused(1));
    block_on(Memory.expected_unused(1));
    assert_eq!(block_on(Memory.mutable(1)), 1);
    assert_eq!(block_on(Memory.expected_mutable(1)), 1);
    assert_eq!(block_on(Memory.named(1)), 1);
    assert_eq!(block_on(Memory.pattern((1, 2))), 1);
    assert_eq!(block_on(Memory.expected_name(1)), 1);
    block_on(Memory.conditional(1, 2));
    block_on(Memory.receiver());
}
