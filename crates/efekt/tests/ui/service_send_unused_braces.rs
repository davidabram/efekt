#![deny(unused_braces)]

use efekt::service;

#[rustfmt::skip]
#[service(send)]
trait Clock {
    async fn now(&self) -> u64 { { 42 } }

    async fn limit(&self, time: u64) -> u64 {
        if { time > 42 } { 42 } else { time }
    }
}

fn main() {}
