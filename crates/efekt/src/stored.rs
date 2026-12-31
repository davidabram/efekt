//! What `#[effect]` relies on when it follows a result through a variable.
//!
//! A macro sees the name of a variable, but neither its type nor what a macro of the user does with
//! the name. So it generates calls of these functions, in a branch that never runs. They do not
//! compile if the variable is something else than it seems.

use core::marker::PhantomData;

/// The type of a variable.
pub struct Typed<T>(PhantomData<fn() -> T>);

/// The type of a variable, without any conversion.
#[must_use]
pub fn type_of<T>(_: &T) -> Typed<T> {
    Typed(PhantomData)
}

/// Requires that a variable is a `Result`, or a reference to one that nothing can change meanwhile.
pub fn is_stored<T: Stored>(_: &Typed<T>) {}

/// Requires that a variable is a `Result`, whose methods come before those of traits for references.
pub fn is_result<T, E>(_: &Typed<Result<T, E>>) {}

/// Requires that a variable is a reference to a `Result`.
pub fn is_reference<T, E>(_: &Typed<&Result<T, E>>) {}

/// A value that has one outcome as long as it exists.
#[diagnostic::on_unimplemented(
    message = "cannot follow the outcome of `{Self}`",
    label = "this is neither a `Result` nor a shared reference to one",
    note = "the contract of this function depends on the outcome, so the outcome of a variable must \
            not change while the function uses it"
)]
pub trait Stored {}

impl<T, E> Stored for Result<T, E> {}

impl<T: Stored + ?Sized> Stored for &T {}

/// Has the same name as a variable, up to a prefix, and the same scope.
///
/// Two variables can have names that look the same, if one of them comes from a macro. What this
/// companion of a variable resolves to tells which of them a name refers to.
#[derive(Clone, Copy)]
pub struct Companion<const NUMBER: usize>;

/// Requires that the name of a variable refers to the one that `#[effect]` takes it for.
pub fn is_companion<const NUMBER: usize, C: Belongs<NUMBER>>(_: &C) {}

/// The companion of the variable with this number.
#[diagnostic::on_unimplemented(
    message = "cannot tell which variable this name refers to",
    label = "a macro introduces another variable with the same name",
    note = "give one of the variables another name"
)]
pub trait Belongs<const NUMBER: usize> {}

impl<const NUMBER: usize> Belongs<NUMBER> for Companion<NUMBER> {}

/// What the methods of [`Methods`] return.
pub struct Inherent;

/// Methods that have the names of those of `Result`, but take the value itself.
///
/// The compiler considers such a method before one that borrows the value, even if the latter belongs
/// to the type. So a trait of the user could replace `is_ok`. If there is such a trait where this one
/// is imported, the compiler cannot decide between the two.
#[expect(
    clippy::wrong_self_convention,
    reason = "only a method that takes the value conflicts with others that do"
)]
pub trait Methods: Sized {
    /// Stands for [`Result::is_ok`].
    fn is_ok(self) -> Inherent;
    /// Stands for [`Result::is_err`].
    fn is_err(self) -> Inherent;
    /// Stands for [`Result::as_ref`].
    fn as_ref(self) -> Inherent;
}

impl<T, E> Methods for Result<T, E> {
    fn is_ok(self) -> Inherent {
        Inherent
    }

    fn is_err(self) -> Inherent {
        Inherent
    }

    fn as_ref(self) -> Inherent {
        Inherent
    }
}

/// Stands for a value of the same type. This never runs.
///
/// # Panics
///
/// Always panics.
#[must_use]
pub fn like<T>(_: &T) -> T {
    unreachable!()
}

/// Requires that a method is the one of [`Methods`].
pub fn is_inherent(_: &Inherent) {}
