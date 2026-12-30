//! How often an effect can occur, stated as types.
//!
//! A grade exists only at compile time. [`grade!`](macro@crate::grade) and
//! [`#[effects]`](macro@crate::effect#effects) write these types, so there is rarely a reason to name
//! them. They appear in signatures and in the messages of the compiler.
//!
//! # Grades
//!
//! The grade of an effect is an associated type, [`Planned::Grade`](crate::Planned::Grade):
//!
//! | Grade | Meaning |
//! |---|---|
//! | `()` | No label occurs. |
//! | `(Occurs<L, B>, G)` | `L` occurs as often as the bound `B` allows, in addition to `G`. |
//! | [`Then<G, H>`](Then) | `G`, followed by `H`. |
//! | [`Optional<G>`](Optional) | `G`, or nothing. |
//! | [`Ungraded`] | Nothing is known. |
//!
//! A bound is [`Exactly<N>`](Exactly), [`AtMost<N>`](AtMost), [`AtLeast<N>`](AtLeast),
//! [`Between<M, N>`](Between) or [`Unlimited`]. All of them denote a range from a least to a greatest
//! number of occurrences.
//!
//! # Numbers
//!
//! A number is a list of decimal digits that begins with the last one. `Times<7>` is 7, and
//! `Times<2, Times<1>>` is 12. There are no leading zeros, so `Times<0, Times<0>>` is not a number.
//!
//! A sum is never truncated. If numbers have more than eleven digits, the compiler can reach its
//! default recursion limit when it adds them, which is an error.
//!
//! # Checks
//!
//! A contract is a list of labels with their bounds. The compiler finds each label of an operation in
//! that list by type, and adds the range of the operation to the range that it has inferred so far:
//!
//! | Composition | Least | Greatest |
//! |---|---|---|
//! | One after the other | `a + b` | `a + b` |
//! | Either one | `min(a, b)` | `max(a, b)` |
//! | Possibly skipped | 0 | `a` |
//! | In a loop | 0 | unbounded, or 0 if `a` is 0 |
//!
//! The greatest number is compared with the contract after every operation, and the least one wherever
//! the function can end. A label that is not in the list, and a grade that is not one of the types
//! above, have no implementation to add them, which is an error.

use core::marker::PhantomData;

pub(crate) mod count;
pub(crate) mod flow;
pub(crate) mod iteration;

use count::Number;

/// A number, as the last of its decimal digits and the number of its tens.
pub struct Times<const DIGIT: u8, Tens = ()>(PhantomData<Tens>);

/// More occurrences than any number.
pub enum WithoutLimit {}

/// How often a label occurs, as a range.
///
/// There is no need to implement this trait.
#[diagnostic::on_unimplemented(message = "`{Self}` is not a bound on the occurrences of an effect")]
pub trait Bound {
    /// The least number of occurrences.
    type Min: Number;

    /// The greatest number of occurrences.
    type Max: Number;
}

/// `N` occurrences whenever the effect ends normally, with or without an error.
pub struct Exactly<N>(PhantomData<N>);

impl<N: Number> Bound for Exactly<N> {
    type Min = N;
    type Max = N;
}

/// No more than `N` occurrences at any time.
pub struct AtMost<N>(PhantomData<N>);

impl<N: Number> Bound for AtMost<N> {
    type Min = Times<0>;
    type Max = N;
}

/// `N` or more occurrences whenever the effect ends normally, with or without an error.
pub struct AtLeast<N>(PhantomData<N>);

impl<N: Number> Bound for AtLeast<N> {
    type Min = N;
    type Max = WithoutLimit;
}

/// No more than `N` occurrences at any time, and `M` or more whenever the effect ends normally.
pub struct Between<M, N>(PhantomData<(M, N)>);

impl<M: Number, N: Number> Bound for Between<M, N> {
    type Min = M;
    type Max = N;
}

/// Any number of occurrences.
pub enum Unlimited {}

impl Bound for Unlimited {
    type Min = Times<0>;
    type Max = WithoutLimit;
}

/// The label `L` occurs as often as the bound `B` allows.
pub struct Occurs<L: ?Sized, B>(PhantomData<B>, PhantomData<L>);

/// The grade `G`, followed by the grade `H`.
pub struct Then<G, H>(PhantomData<(G, H)>);

/// The grade `G`, or nothing.
pub struct Optional<G>(PhantomData<G>);

/// The grade `G`, followed by the grade `H` unless the first effect ends the sequence.
pub type ThenOptional<G, H> = Then<G, Optional<H>>;

/// The grade of an effect whose occurrences are not known.
///
/// This differs from `()`, which states that nothing occurs. No contract accepts it.
pub enum Ungraded {}
