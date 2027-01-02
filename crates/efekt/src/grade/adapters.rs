//! Evidence that the methods in a chain such as `items.iter().skip(10).take(20)` are those of [`Iterator`].
//!
//! The macro only sees the names of methods, which can belong to a type or a trait of the user. For a value, the
//! compiler looks for a method in this order: methods of the type that take the value itself, those of traits in
//! scope, and then the same with a reference to the value. So `take` is the one of [`Iterator`] if
//!
//! 1. the type has no such method, which is known for the types of the standard library, see [`Standard`],
//! 2. no other trait in scope has a `take` for it that takes the value itself. Where [`Iterator`] is in scope, the
//!    compiler could not decide between the two, and reports that,
//! 3. [`Iterator`] is in scope, which is not certain in a module without the prelude. Without it, the method takes a
//!    reference. Where [`Fallback`] is in scope, the compiler finds the one of that, or cannot decide again.
//!
//! The evidence consists of two closures that never run, next to the calls of the user: one with [`Iterator`] and one
//! with [`Fallback`]. Both call the methods for the type of the iterator itself. Another type would prove nothing,
//! because a trait of the user can have different methods for the two.
//!
//! The adapters themselves are types of the standard library again. So that has to be known only for the iterator at
//! the beginning of a chain, and [`Iterator`] is in scope for all methods if it is for the first one.

use core::iter::{
    Chain, Cloned, Copied, Empty, Enumerate, Filter, FilterMap, Map, Rev, Skip, StepBy, Take, Zip,
};
use core::ops::{Range, RangeInclusive};

use super::iteration::{Iterations, Unknown, iterations};
use crate::stored::Typed;

/// An iterator of the standard library, which has no methods of its own with the names of adapters.
#[diagnostic::on_unimplemented(
    message = "it is not certain which methods `{Self}` has",
    label = "the contract depends on how many elements this iterator visits"
)]
pub trait Standard {}

macro_rules! standard {
    ($([$($parameter:tt)*] $iterator:ty),* $(,)?) => {
        $(impl<$($parameter)*> Standard for $iterator {})*
    };
}

standard! {
    [T] core::slice::Iter<'_, T>,
    [T] core::slice::IterMut<'_, T>,
    [T, const N: usize] core::array::IntoIter<T, N>,
    [T] Range<T>,
    [T] RangeInclusive<T>,
    [I, J] Chain<I, J>,
    [I] Cloned<I>,
    [I] Copied<I>,
    [T] Empty<T>,
    [I] Enumerate<I>,
    [I, F] Filter<I, F>,
    [I, F] FilterMap<I, F>,
    [I, F] Map<I, F>,
    [I] Rev<I>,
    [I] Skip<I>,
    [I] StepBy<I>,
    [I] Take<I>,
    [I, J] Zip<I, J>,
}

#[cfg(feature = "alloc")]
impl<T> Standard for alloc::vec::IntoIter<T> {}

/// Returns the iterator at the beginning of a chain, if all methods of the chain are adapters.
///
/// The first closure calls them where [`Iterator`] is in scope, and the second one where [`Fallback`] is.
#[inline(always)]
#[expect(
    clippy::inline_always,
    reason = "only the type of the iterator matters"
)]
pub fn adapted<I: Standard, O, A: Adapted>(
    iterator: I,
    _: impl FnOnce(I) -> O,
    _: impl FnOnce(I) -> A,
) -> I {
    iterator
}

/// Returns the iterator at the beginning of a chain, which can be anything.
///
/// `C` says how often a loop over the whole chain runs if its methods are adapters. The number is unknown if
/// that is not certain. The closures are those of [`adapted`], after one that finds out whether `I` is `Standard`.
#[inline(always)]
#[expect(
    clippy::inline_always,
    reason = "only the type of the iterator matters"
)]
pub fn limited<I, C, O, F: Found>(
    iterator: I,
    _: impl FnOnce(Typed<I>) -> Iterations<C>,
    _: impl FnOnce(Typed<I>) -> O,
    _: impl FnOnce(Typed<I>) -> F,
    _: Iterations<F::Count<C>>,
) -> I {
    iterator
}

/// What is known if `I` is a `Standard` iterator.
///
/// The compiler finds these methods before those of [`Untrusted`], which need another reference.
pub trait Trusted<I> {
    /// Returns the number of iterations `C`.
    fn __efekt_iterations<C>(&self) -> Iterations<C> {
        iterations()
    }

    /// Stands for the iterator.
    fn __efekt_iterator(&self) -> I {
        unreachable!("the evidence never runs")
    }
}

impl<I: Standard> Trusted<I> for Typed<I> {}

/// What is known about any other iterator.
pub trait Untrusted {
    /// Returns an unknown number of iterations instead of `C`.
    fn __efekt_iterations<C>(&self) -> Iterations<Unknown> {
        iterations()
    }

    /// Stands for an iterator with all adapters, because the other one might not have them.
    fn __efekt_iterator(&self) -> Empty<()> {
        core::iter::empty()
    }
}

impl<I> Untrusted for &Typed<I> {}

/// What the methods of a chain return if all of them are adapters.
#[diagnostic::on_unimplemented(
    message = "these methods are not those of `core::iter::Iterator`",
    label = "the contract depends on how many elements this iterator visits"
)]
pub trait Adapted {}

impl<I: Standard> Adapted for I {}

/// What the methods of a chain return, whether they are adapters or not.
pub trait Found {
    /// How often a loop runs that runs `C` times if the methods are adapters.
    type Count<C>;
}

impl<I: Standard> Found for I {
    type Count<C> = C;
}

/// The result of a method that is not the one of [`Iterator`].
pub struct Missing;

impl Found for Missing {
    type Count<C> = Unknown;
}

/// The methods that the compiler finds for a `Standard` iterator where [`Iterator`] is not in scope.
///
/// They take a reference, so the compiler prefers those of [`Iterator`].
pub trait Fallback {
    /// Found instead of [`Iterator::enumerate`].
    fn enumerate(&self) -> Missing {
        Missing
    }
    /// Found instead of [`Iterator::filter`].
    fn filter(&self, _: impl FnMut(&()) -> bool) -> Missing {
        Missing
    }
    /// Found instead of [`Iterator::filter_map`].
    fn filter_map(&self, _: impl FnMut(()) -> Option<()>) -> Missing {
        Missing
    }
    /// Found instead of [`Iterator::rev`].
    fn rev(&self) -> Missing {
        Missing
    }
    /// Found instead of [`Iterator::skip`].
    fn skip(&self, _: usize) -> Missing {
        Missing
    }
    /// Found instead of [`Iterator::take`].
    fn take(&self, _: usize) -> Missing {
        Missing
    }
}

impl<I: Standard> Fallback for I {}

impl Fallback for Missing {}
