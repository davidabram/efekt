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
//! | [`AndThen<G, H>`](AndThen) | `G`, followed by `H` if `G` succeeds. |
//! | [`OrElse<G, H>`](OrElse) | `G`, followed by `H` if `G` fails. |
//! | [`Ungraded`] | Nothing is known. |
//!
//! A bound is [`Exactly<N>`](Exactly), [`AtMost<N>`](AtMost), [`AtLeast<N>`](AtLeast),
//! [`Between<M, N>`](Between) or [`Unlimited`]. All of them denote a range from a least to a greatest
//! number of occurrences.
//!
//! [`OnOutcome<S, F>`](OnOutcome) is the bound `S` for an effect that succeeds, and `F` for one that
//! fails. Every other bound is the same for both.
//!
//! # Numbers
//!
//! A number is a list of decimal digits that begins with the last one. `Times<7>` is 7, and
//! `Times<2, Times<1>>` is 12. There are no leading zeros, so `Times<0, Times<0>>` is not a number.
//!
//! A sum is never truncated. If numbers have more than eleven digits, the compiler can reach its
//! default recursion limit when it adds them, which is an error.
//!
//! [`Linear<C, T>`](Linear) is a number that depends on the lengths of slices. `C` is the constant part,
//! and `T` lists how often each length counts. `1 + 2 * items.len()` is
//! `Linear<Times<1>, Each<items_len, Times<2>>>`. Every function has types such as `items_len` of its own
//! to name the lengths of its slices in messages. In its signature, they are [`Argument<0>`](Argument) for
//! the first parameter, and so on. [`Depends`] marks such a contract, and callers replace the lengths by
//! those of their arguments.
//!
//! If not every element counts the same, the factor is a list: in [`First<N, K, R>`](First), each of the first
//! `N` elements counts `K`, and `R` says the same about the others. `items.len().min(10)` has the factor
//! `First<Times<0, Times<1>>, Times<1>, Times<0>>`, and for `items.len().saturating_sub(10)`, the last two are
//! exchanged. There is only one such list for each number, and for both of these together, it is `Times<1>`.
//!
//! The name of a constant is never a part of a number. The compiler evaluates it where the contract is, so it makes
//! no difference to anybody else whether a contract has the constant or its value.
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
//!
//! # Outcomes
//!
//! Every grade has a range for a success and one for an error. Whoever does not know the outcome joins
//! them, as in "either one" above. If `g` and `h` are the grades of two effects:
//!
//! | Composition | On success | On error |
//! |---|---|---|
//! | `Then<G, H>` | both joined | both joined |
//! | `AndThen<G, H>`, or `?` after `g` | `g.ok + h.ok` | `g.err`, or `g.ok + h.err` |
//! | `OrElse<G, H>` | `g.ok`, or `g.err + h.ok` | `g.err + h.err` |
//!
//! If a contract depends on the outcome, the greater one of both limits holds until the outcome is
//! known. Where the function returns a success, an error, or something whose outcome is not known, the
//! range has to be within the bound for that outcome, or for both of them.

use core::marker::PhantomData;

pub(crate) mod adapters;
pub(crate) mod arguments;
pub(crate) mod collections;
pub(crate) mod constants;
pub(crate) mod count;
pub(crate) mod flow;
pub(crate) mod iteration;
pub(crate) mod linear;
pub(crate) mod outcome;
pub(crate) mod pieces;

use count::{Compare, Number, Ordering, Select};
use outcome::Judge;
use sealed::Sealed;

mod sealed {
    /// Keeps other crates from implementing [`Bound`](super::Bound), whose types have to agree.
    pub trait Sealed {}
}

/// A number, as the last of its decimal digits and the number of its tens.
pub struct Times<const DIGIT: u8, Tens = ()>(PhantomData<Tens>);

/// More occurrences than any number.
pub enum WithoutLimit {}

/// A number that depends on the lengths of slices: `C + T - D`.
///
/// `T` is a list of [`Each`]. Only messages about the inside of a loop contain `D`, for the iteration that is
/// not complete yet.
pub struct Linear<C, T, D = Times<0>>(PhantomData<(C, T, D)>);

/// `K` times the length `L`, in addition to the lengths in `T`.
pub struct Each<L, K, T = ()>(PhantomData<(L, K, T)>);

/// The factor of a length of which not every element counts the same: `K` for each of the first `N` elements, and
/// `R` for those after them.
///
/// `items.len().min(10)` counts the first 10 elements once and the others not at all, so the factor is
/// `First<Times<0, Times<1>>, Times<1>, Times<0>>`. `R` can be another `First`.
pub struct First<N, K, R>(PhantomData<(N, K, R)>);

/// The length of a slice that a function takes as the parameter at this position, beginning with 0.
pub enum Argument<const POSITION: usize> {}

/// The contract `G` of a function with parameters of the types `A`, if it depends on their lengths.
///
/// Callers that await the function directly replace each [`Argument`] by what they know about the slice at
/// that position. For everything else, such as combinators, it can be any number.
///
/// Only [`#[effect]`](macro@crate::effect) can state that for its own function. If another function has this
/// grade in its signature, for example because it returns the effect of a function with such a contract,
/// nobody knows which of its arguments the contract is about. Callers then cannot use the lengths of theirs.
pub struct Depends<A, G>(PhantomData<(A, G)>);

/// Marks a contract that has the same bounds for both outcomes.
#[doc(hidden)]
pub enum Same {}

/// Marks a contract whose bounds depend on the outcome.
#[doc(hidden)]
pub enum Different {}

/// How often a label occurs, as a range.
///
/// Other crates cannot implement this trait.
#[diagnostic::on_unimplemented(message = "`{Self}` is not a bound on the occurrences of an effect")]
pub trait Bound: Sealed {
    /// The least number of occurrences.
    type Min: Number;

    /// The greatest number of occurrences.
    type Max: Number;

    /// The bound for an effect that succeeds.
    type Success: Bound;

    /// The bound for an effect that fails.
    type Failure: Bound;

    /// Whether both of them are the same.
    #[doc(hidden)]
    type Outcomes: Judge;
}

/// `N` occurrences whenever the effect ends normally, with or without an error.
pub struct Exactly<N>(PhantomData<N>);

impl<N> Sealed for Exactly<N> {}

impl<N: Number> Bound for Exactly<N> {
    type Min = N;
    type Max = N;
    type Success = Self;
    type Failure = Self;
    type Outcomes = Same;
}

/// No more than `N` occurrences at any time.
pub struct AtMost<N>(PhantomData<N>);

impl<N> Sealed for AtMost<N> {}

impl<N: Number> Bound for AtMost<N> {
    type Min = Times<0>;
    type Max = N;
    type Success = Self;
    type Failure = Self;
    type Outcomes = Same;
}

/// `N` or more occurrences whenever the effect ends normally, with or without an error.
pub struct AtLeast<N>(PhantomData<N>);

impl<N> Sealed for AtLeast<N> {}

impl<N: Number> Bound for AtLeast<N> {
    type Min = N;
    type Max = WithoutLimit;
    type Success = Self;
    type Failure = Self;
    type Outcomes = Same;
}

/// No more than `N` occurrences at any time, and `M` or more whenever the effect ends normally.
pub struct Between<M, N>(PhantomData<(M, N)>);

impl<M, N> Sealed for Between<M, N> {}

impl<M: Number, N: Number> Bound for Between<M, N> {
    type Min = M;
    type Max = N;
    type Success = Self;
    type Failure = Self;
    type Outcomes = Same;
}

/// Any number of occurrences.
pub enum Unlimited {}

impl Sealed for Unlimited {}

impl Bound for Unlimited {
    type Min = Times<0>;
    type Max = WithoutLimit;
    type Success = Self;
    type Failure = Self;
    type Outcomes = Same;
}

/// `S` if the effect succeeds, and `F` if it fails.
///
/// Until the outcome is known, there are no more occurrences than the greater one of both limits.
pub struct OnOutcome<S, F>(PhantomData<(S, F)>);

impl<S, F> Sealed for OnOutcome<S, F> {}

impl<S: Bound, F: Bound> Bound for OnOutcome<S, F>
where
    S::Min: Compare<F::Min>,
    S::Max: Compare<F::Max>,
    Ordering<S::Min, F::Min>: Select<S::Min, F::Min>,
    Ordering<S::Max, F::Max>: Select<S::Max, F::Max>,
    count::Min<S::Min, F::Min>: Number,
    count::Max<S::Max, F::Max>: Number,
{
    type Min = count::Min<S::Min, F::Min>;
    type Max = count::Max<S::Max, F::Max>;
    type Success = S::Success;
    type Failure = F::Failure;
    type Outcomes = Different;
}

/// The label `L` occurs as often as the bound `B` allows.
pub struct Occurs<L: ?Sized, B>(PhantomData<B>, PhantomData<L>);

/// The grade `G`, followed by the grade `H`.
pub struct Then<G, H>(PhantomData<(G, H)>);

/// The grade `G`, or nothing.
pub struct Optional<G>(PhantomData<G>);

/// The grade `G`, followed by the grade `H` unless the first effect ends the sequence.
///
/// # No longer the grade of combinators
///
/// This was the grade of `and_then`, `or_else` and `zip` before grades had outcomes. It does not tell
/// which of the two outcomes ends the sequence. A signature that states it for one of them has to change:
///
/// | Combinator | Grade |
/// |---|---|
/// | [`and_then`](crate::Effect::and_then), [`zip`](crate::Effect::zip) | [`AndThen<G, H>`](AndThen) |
/// | [`or_else`](crate::Effect::or_else) | [`OrElse<G, H>`](OrElse) |
/// | Any | A contract, with [`check_grade`](crate::Effect::check_grade) |
///
/// The last one is usually shorter, and does not change if the combinators do. It can be as wide as
/// this type was, or more precise:
///
/// ```
/// use efekt::grade::AndThen;
/// use efekt::{Computation, Effect, effect, grade};
///
/// # struct Read;
/// # #[efekt::service]
/// # trait Database { #[emits(Read)] async fn find(&self, id: u64) -> Result<u64, String>; }
/// # #[effect]
/// # #[requires(Database)]
/// # #[effects(Read = exactly(1))]
/// # async fn load(id: u64) -> Result<u64, String> { env.database().find(id).await }
/// type Once = grade!(Read = exactly(1));
/// type OnceOrTwice = grade!(Read = between(1, 2));
/// type Precise = grade!(on_ok(Read = exactly(2)), on_err(Read = between(1, 2)));
///
/// fn spelled_out<R: HasDatabase>(
///     id: u64,
/// ) -> Effect<impl Computation<R, Output = u64, Error = String, Grade = AndThen<Once, Once>>> {
///     load(id).and_then(load)
/// }
///
/// fn checked<R: HasDatabase>(
///     id: u64,
/// ) -> Effect<impl Computation<R, Output = u64, Error = String, Grade = OnceOrTwice>> {
///     load(id).and_then(load).check_grade()
/// }
///
/// fn more_precise<R: HasDatabase>(
///     id: u64,
/// ) -> Effect<impl Computation<R, Output = u64, Error = String, Grade = Precise>> {
///     load(id).and_then(load).check_grade()
/// }
/// ```
///
/// Nothing converts this type into one of the others, because nobody knows which one is right.
pub type ThenOptional<G, H> = Then<G, Optional<H>>;

/// The grade `G`, followed by the grade `H` if the first effect succeeds.
///
/// It succeeds if both effects do.
pub struct AndThen<G, H>(PhantomData<(G, H)>);

/// The grade `G`, followed by the grade `H` if the first effect fails.
///
/// It fails if both effects do.
pub struct OrElse<G, H>(PhantomData<(G, H)>);

/// The grade of an effect whose occurrences are not known.
///
/// This differs from `()`, which states that nothing occurs. No contract accepts it.
pub enum Ungraded {}
