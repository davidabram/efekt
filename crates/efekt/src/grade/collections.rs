//! Which types have a length that a contract can depend on.
//!
//! The macro only sees how a type is written, and a method is no more than a name. Both could belong to
//! something else, whose length is none or changes. So the description of a function comes with evidence that
//! the compiler checks: that a parameter really has one of these types, and that a method is the one of the
//! standard library. Neither is necessary for `&[T]`, which nothing else can look like, and whose own methods
//! come before those of any trait.

#[cfg(feature = "alloc")]
use alloc::vec::Vec;

use super::iteration::Visits;
use crate::stored::Inherent;

/// A list whose length cannot change as long as it is neither mutable nor behind a mutable reference.
#[diagnostic::on_unimplemented(
    message = "the length of `{Self}` is not certain",
    label = "a contract depends on the length of this",
    note = "a contract can depend on the length of `&[T]`, `[T; N]`, `&[T; N]`, `Vec<T>` and `&Vec<T>`",
    note = "`Vec` needs the feature `alloc` of `efekt`"
)]
pub trait Collection {}

impl<T, const N: usize> Collection for [T; N] {}

#[cfg(feature = "alloc")]
impl<T> Collection for Vec<T> {}

impl<C: Collection> Collection for &C {}

/// Requires that a type is a list of the standard library.
pub const fn is_collection<C: Collection>() {}

/// Methods that have the names of those of a slice, but take the value itself.
///
/// The compiler finds the methods of a slice through a list only after all methods of the list itself, which
/// includes those of traits. If such a trait is in scope where this one is imported as well, the compiler cannot
/// decide between the two, just like for [`Methods`](crate::stored::Methods).
#[expect(
    clippy::iter_not_returning_iterator,
    clippy::wrong_self_convention,
    reason = "only the names matter"
)]
pub trait SliceMethods: Sized {
    /// Stands for [`slice::as_slice`](Vec::as_slice).
    fn as_slice(self) -> Inherent {
        Inherent
    }
    /// Stands for [`slice::first`].
    fn first(self) -> Inherent {
        Inherent
    }
    /// Stands for [`slice::get`].
    fn get(self) -> Inherent {
        Inherent
    }
    /// Stands for [`slice::is_empty`].
    fn is_empty(self) -> Inherent {
        Inherent
    }
    /// Stands for [`slice::iter`].
    fn iter(self) -> Inherent {
        Inherent
    }
    /// Stands for [`slice::last`].
    fn last(self) -> Inherent {
        Inherent
    }
    /// Stands for [`slice::len`].
    fn len(self) -> Inherent {
        Inherent
    }
    /// Stands for [`slice::split_at`].
    fn split_at(self) -> Inherent {
        Inherent
    }
    /// Stands for [`slice::split_first`].
    fn split_first(self) -> Inherent {
        Inherent
    }
    /// Stands for [`slice::split_last`].
    fn split_last(self) -> Inherent {
        Inherent
    }
}

impl<C: Collection> SliceMethods for C {}

impl<T, const N: usize> Visits for [T; N] {}

impl<T, const N: usize> Visits for &[T; N] {}

#[cfg(feature = "alloc")]
impl<T> Visits for Vec<T> {}

#[cfg(feature = "alloc")]
impl<T> Visits for &Vec<T> {}
