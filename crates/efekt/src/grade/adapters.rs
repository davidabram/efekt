//! Evidence that the methods in a chain such as `items.iter().skip(10).take(20)` are those of [`Iterator`].
//!
//! The macro only sees the names of methods, which can belong to a type or a trait of the user. For a value, the
//! compiler looks for a method in this order: methods of the type that take the value itself, those of traits in
//! scope, and then the same with a reference to the value. So `take` is the one of [`Iterator`] if
//!
//! 1. the type has no such method, which is known for the types of the standard library, see [`Standard`],
//! 2. no other trait has a `take` for it that takes the value itself. Where [`Iterator`] is in scope, the compiler
//!    could not decide between the two, and reports that,
//! 3. [`Iterator`] is in scope, which is not certain in a module without the prelude. There, a [`Witness`] has the
//!    method only if it is.
//!
//! The adapters themselves are types of the standard library again. So that has to be known only for the iterator at
//! the beginning of a chain. The evidence consists of closures that never run, next to the calls of the user.

use core::iter::{
    Chain, Cloned, Copied, Empty, Enumerate, Filter, FilterMap, Map, Rev, Skip, StepBy, Take, Zip,
};
use core::marker::PhantomData;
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
/// The first closure calls them where [`Iterator`] is in scope, and the second one for a `Witness`.
#[inline(always)]
#[expect(
    clippy::inline_always,
    reason = "only the type of the iterator matters"
)]
pub fn adapted<I: Standard, O, W: Found>(
    iterator: I,
    _: impl FnOnce(I) -> O,
    _: impl FnOnce(Witness) -> W,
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
pub fn limited<I, C, O, W: Found>(
    iterator: I,
    _: impl FnOnce(Typed<I>) -> Iterations<C>,
    _: impl FnOnce(Typed<I>) -> O,
    _: impl FnOnce(Witness) -> W,
    _: Iterations<W::Count<C>>,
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

/// An iterator that has adapters only where [`Iterator`] is in scope.
///
/// Another trait can only have such a method for every type. If it takes a reference, it cannot return the adapter
/// that the one of [`Iterator`] does, because nothing can copy the witness.
pub struct Witness(PhantomData<*mut ()>);

impl Iterator for Witness {
    type Item = Self;

    fn next(&mut self) -> Option<Self> {
        None
    }
}

impl DoubleEndedIterator for Witness {
    fn next_back(&mut self) -> Option<Self> {
        None
    }
}

impl ExactSizeIterator for Witness {}

/// What the methods of a chain return for a [`Witness`].
#[diagnostic::on_unimplemented(
    message = "these methods are not those of `core::iter::Iterator`",
    label = "the contract depends on how many elements this iterator visits"
)]
pub trait Found {
    /// How often a loop runs that runs `C` times if the methods are adapters.
    type Count<C>;
}

impl Found for Witness {
    type Count<C> = C;
}

macro_rules! found {
    ($([$($parameter:tt)*] $iterator:ty),* $(,)?) => {
        $(
            impl<I: Found, $($parameter)*> Found for $iterator {
                type Count<C> = I::Count<C>;
            }
        )*
    };
}

found! {
    [] Enumerate<I>,
    [F] Filter<I, F>,
    [F] FilterMap<I, F>,
    [] Rev<I>,
    [] Skip<I>,
    [] Take<I>,
}

/// The result of a method that is not the one of [`Iterator`].
pub struct Missing;

impl Found for Missing {
    type Count<C> = Unknown;
}

/// The methods that the compiler finds for a `Witness` where [`Iterator`] is not in scope.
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

impl Fallback for Witness {}

impl Fallback for Missing {}
