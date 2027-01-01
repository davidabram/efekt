//! A label that has the same name as the type that stands for the length of a slice.
//!
//! The generated code declares that type in the body. There it hides the label, but not in the signature.

#![allow(non_camel_case_types)]

use efekt::grade::{Exactly, Occurs, Times};
use efekt::{Computation, Effect, effect};

struct ids_len;

type Once<L> = (Occurs<L, Exactly<Times<1>>>, ());

fn perform<L, R>() -> Effect<impl Computation<R, Output = (), Error = String, Grade = Once<L>>> {
    Effect::succeed(()).assume_grade()
}

#[effect]
#[effects(ids_len = exactly(1))]
async fn without_slices(_ids: &[u64]) -> Result<(), String> {
    perform::<ids_len, _>().await
}

/// This contract does not depend on the slice after all.
#[effect]
#[effects(ids_len = exactly(ids.len() * 0 + 1))]
async fn with_a_slice_that_does_not_matter(ids: &[u64]) -> Result<(), String> {
    let _ = ids;
    perform::<ids_len, _>().await
}

/// Performs another effect than the signature states.
#[effect]
#[effects(ids_len = exactly(1), str = at_most(ids.len()))]
async fn with_a_slice(ids: &[u64]) -> Result<(), String> {
    let _ = ids;
    perform::<ids_len, _>().await
}

fn main() {}
