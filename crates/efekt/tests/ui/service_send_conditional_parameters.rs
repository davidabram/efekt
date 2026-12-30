#![deny(warnings)]

use efekt::service;
use pollster::block_on;

#[service(send)]
trait Store {
    async fn disabled(&self, #[cfg(any())] key: u64) {}

    async fn enabled(&self, #[cfg(all())] key: u64) -> u64 {
        key
    }

    async fn disabled_wildcard(&self, #[cfg(any())] _: String) {}

    async fn enabled_wildcard(&self, #[cfg(all())] _: String) {}

    async fn disabled_underscore(&self, #[cfg(any())] _key: u64) {}

    async fn enabled_underscore(&self, #[cfg(all())] _key: u64) {}

    async fn disabled_pattern(&self, #[cfg(any())] (a, b): (u64, u64)) {}

    async fn enabled_pattern(&self, #[cfg(all())] (a, b): (u64, u64)) -> u64 {
        a + b
    }

    async fn disabled_mutable(&self, #[cfg(any())] mut key: u64) {}

    async fn enabled_mutable(&self, #[cfg(all())] mut key: u64) -> u64 {
        key += 1;
        key
    }

    async fn disabled_by_attribute(&self, #[cfg_attr(all(), cfg(any()))] key: u64) {}

    async fn enabled_by_attribute(&self, #[cfg_attr(all(), cfg(all()))] key: u64) -> u64 {
        key
    }

    async fn not_disabled_by_attribute(&self, #[cfg_attr(any(), cfg(any()))] key: u64) -> u64 {
        key
    }

    async fn disabled_by_nested_attributes(
        &self,
        #[cfg_attr(all(), cfg_attr(all(), cfg(any())))] key: u64,
    ) {
    }

    async fn disabled_by_one_of_several(
        &self,
        #[cfg(all())]
        #[cfg(any())]
        key: u64,
        #[cfg(all())]
        #[cfg_attr(all(), cfg(any()))]
        _: u64,
    ) {
    }

    async fn enabled_by_all_of_several(
        &self,
        #[cfg(all())]
        #[cfg_attr(all(), cfg(not(any())))]
        key: u64,
    ) -> u64 {
        key
    }

    async fn borrowed<'a>(
        &self,
        #[cfg(any())] first: &'a str,
        #[cfg(all())] second: &'a str,
        #[cfg(any())] _: &str,
    ) -> &'a str {
        second
    }

    async fn alternatives(
        &self,
        #[cfg(any())] key: String,
        #[cfg(not(any()))] key: u64,
        #[cfg(any())] (a, b): (u64, u64),
        #[cfg(not(any()))] (a, b): (u64, u64),
        #[cfg(any())] _: String,
        last: u64,
    ) -> u64 {
        key + a + b + last
    }

    async fn with_other_attributes(
        &self,
        #[cfg(all())]
        #[allow(clippy::ptr_arg)]
        key: &String,
        #[cfg(any())]
        #[allow(clippy::ptr_arg)]
        absent: &String,
    ) -> usize {
        key.len()
    }

    async fn without_receiver(#[cfg(any())] self, key: u64) -> u64
    where
        Self: Sized,
    {
        key
    }
}

struct Memory;

impl Store for Memory {}

fn send<T: Send>(value: T) -> T {
    value
}

fn main() {
    block_on(send(Memory.disabled()));
    assert_eq!(block_on(send(Memory.enabled(1))), 1);
    block_on(send(Memory.disabled_wildcard()));
    block_on(send(Memory.enabled_wildcard(String::new())));
    block_on(send(Memory.disabled_underscore()));
    block_on(send(Memory.enabled_underscore(1)));
    block_on(send(Memory.disabled_pattern()));
    assert_eq!(block_on(send(Memory.enabled_pattern((1, 2)))), 3);
    block_on(send(Memory.disabled_mutable()));
    assert_eq!(block_on(send(Memory.enabled_mutable(1))), 2);
    block_on(send(Memory.disabled_by_attribute()));
    assert_eq!(block_on(send(Memory.enabled_by_attribute(1))), 1);
    assert_eq!(block_on(send(Memory.not_disabled_by_attribute(1))), 1);
    block_on(send(Memory.disabled_by_nested_attributes()));
    block_on(send(Memory.disabled_by_one_of_several()));
    assert_eq!(block_on(send(Memory.enabled_by_all_of_several(1))), 1);
    assert_eq!(block_on(send(Memory.borrowed("second"))), "second");
    assert_eq!(block_on(send(Memory.alternatives(1, (2, 3), 4))), 10);
    let key = String::from("key");
    assert_eq!(block_on(send(Memory.with_other_attributes(&key))), 3);
    assert_eq!(block_on(send(Memory::without_receiver(1))), 1);
}
