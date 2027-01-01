//! Attempts to run a computation that states a grade of its own.

use std::pin::Pin;
use std::task::{Context, Poll};

use efekt::{Computation, Effect, Planned};

struct Nothing<'a>(&'a [u64]);

impl<'a> Planned for Nothing<'a> {
    type Plan = &'a [u64];
    type Grade = ();
}

impl<'a, R> Computation<R> for Nothing<'a> {
    type Output = ();
    type Error = String;

    fn start(ids: &'a [u64], _: R) -> Self {
        Self(ids)
    }

    fn poll(
        self: Pin<&mut Self>,
        _: &mut Option<R>,
        _: &mut Context<'_>,
    ) -> Poll<Result<(), String>> {
        Poll::Ready(Ok(()))
    }
}

fn nothing(ids: &[u64]) -> Effect<Nothing<'_>> {
    Effect(ids)
}

fn main() {}
