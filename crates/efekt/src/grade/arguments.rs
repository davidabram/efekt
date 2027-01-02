//! How a caller finds out what a contract says about its own slices.
//!
//! The contract of a function can only refer to the parameters of that function. What an argument is, only
//! the caller knows. So [`called`] replaces each length by that of the argument. Everything else treats
//! the lengths as unknown, for example the combinators of [`Effect`](crate::Effect).

use core::marker::PhantomData;

use super::count::{Add, Repeat, Sum};
use super::flow::{Charge, DeclaredIn, LinkedTo, Reachable, Respects, Slot};
use super::iteration::Repeated;
use super::linear::PerElement;
use super::outcome::{Dependent, Divide};
use super::pieces::CountOf;
use super::{
    AndThen, AtLeast, AtMost, Between, Depends, Each, Exactly, Linear, Occurs, OnOutcome, Optional,
    OrElse, Then, Times, Ungraded, Unlimited, WithoutLimit,
};
use crate::computation::Checked;
use crate::perform::Perform;

/// The length of a slice, which a variable next to that of the slice stands for.
///
/// It has the same scope as the variable, and the same origin if macros are involved. So the compiler
/// decides which slice a name refers to. `U` is the length as a list of [`Each`].
pub struct Length<U>(PhantomData<fn() -> U>);

/// Only the macro creates lengths, next to the parameter that has the length.
impl<C, U, V: LinkedTo<C>> LinkedTo<C> for (Length<U>, V) {
    const NEW: Self = (Length(PhantomData), V::NEW);
}

impl<U> Clone for Length<U> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<U> Copy for Length<U> {}

/// The length of a slice without `SKIPPED` of its elements. `U` is the length of the whole slice.
///
/// Such a length only identifies a part of a slice. What it is in numbers depends on the length of the whole
/// slice, so the description of each case states that on its own.
pub struct Part<U, const SKIPPED: u64>(PhantomData<U>);

/// A length that does not depend on anything.
pub struct Constant<const LENGTH: u64>;

/// The length of a slice without `SKIPPED` of its elements.
#[must_use]
pub const fn part<const SKIPPED: u64, U>(_: Length<U>) -> Length<Part<U, SKIPPED>> {
    Length(PhantomData)
}

/// A length that is a literal.
#[must_use]
pub const fn constant<const LENGTH: u64>() -> Length<Constant<LENGTH>> {
    Length(PhantomData)
}

/// Takes the place of a length for a variable that is a `bool`. The number identifies what it says about lengths.
pub struct Fact<const NUMBER: usize>;

/// Stands for the variable with this number, like a length for a slice.
#[must_use]
pub const fn fact<const NUMBER: usize>() -> Length<Fact<NUMBER>> {
    Length(PhantomData)
}

/// Returns a value that says something about the length of a slice.
///
/// The first length belongs to the variable that the user has named, and has the same scope and origin. The second
/// one is that of the slice for which the macro takes it. So this only compiles if both are the same.
#[inline(always)]
#[expect(clippy::inline_always, reason = "only the types of the lengths matter")]
pub fn known<T, U>(value: T, _: Length<U>, _: Length<U>) -> T {
    value
}

/// Takes the place of a [`Length`] if nothing is known about an argument.
#[derive(Clone, Copy)]
pub struct Unmeasured;

/// Starts the operation that a call returns, and tells its slot the grade.
///
/// `function` is the function that is called, and `lengths` contains a [`Length`] or [`Unmeasured`] for each
/// argument.
///
/// A contract that depends on the arguments states the types of all parameters, and the function must have
/// exactly these. So it cannot be a function that only returns an effect which it has received, like
/// `second(users, load_all(orders))`: the type of that effect would have to contain itself.
///
/// A closure could have the same parameters and use them in another order. The macro therefore only calls
/// this if the function is the name of an item. An item has to state what it returns, and only the macro
/// states [`Checked`].
#[inline(always)]
#[expect(clippy::inline_always, reason = "the slot only exists for its type")]
pub fn called<F, A, O, R, L, I>(
    operation: O,
    env: R,
    function: F,
    lengths: L,
    _: Slot<<O::Grade as Apply<A, L, O>>::Output, I>,
) -> O::Future
where
    F: Function<A, Output = O>,
    O: Perform<R>,
    O::Grade: Apply<A, L, O>,
{
    let _ = (function, lengths);
    operation.perform(env)
}

/// A function with parameters of the types `A`.
pub trait Function<A> {
    type Output;
}

macro_rules! functions {
    ($($first:ident $($others:ident)*)?) => {
        $(
            impl<F, O, $first, $($others),*> Function<($first, $($others,)*)> for F
            where
                F: FnOnce($first, $($others),*) -> O,
            {
                type Output = O;
            }

            functions!($($others)*);
        )?
    };
}

functions!(A0 A1 A2 A3 A4 A5 A6 A7 A8 A9 A10 A11);

/// The grade of the operation `O`, which a function with parameters of the types `A` returns for arguments
/// with the lengths `L`.
#[diagnostic::on_unimplemented(
    message = "cannot establish the effect count: ungraded operation inside a graded function",
    label = "nothing is known about the effects of this operation",
    note = "an effect has a grade if its function has `#[effects(...)]`, or if its signature states \
            a `Grade`"
)]
pub trait Apply<A, L, O> {
    type Output;
}

/// The types of the parameters of a function, which a contract about its arguments states as `A`.
#[diagnostic::on_unimplemented(
    message = "cannot tell which slices this effect is about",
    label = "returns the effect of another function",
    note = "the contract of this effect depends on the arguments of the function with the parameters `{A}`; \
            await a call of that function directly, as in `load_all(items).await`"
)]
pub trait Parameters<A> {}

impl<A> Parameters<A> for A {}

macro_rules! constant {
    ($([$($parameter:ident)*] $grade:ty),* $(,)?) => {
        $(impl<$($parameter,)* A, L, O> Apply<A, L, O> for $grade { type Output = Self; })*
    };
}

constant! {
    [] (),
    [H T] (H, T),
    [G H] Then<G, H>,
    [G] Optional<G>,
    [G H] AndThen<G, H>,
    [G H] OrElse<G, H>,
    [] Ungraded,
}

impl<P, A: Parameters<P>, L, G, O: Checked> Apply<A, L, O> for Depends<P, G> {
    type Output = Applied<L, G>;
}

/// The contract `G` for arguments with the lengths `L`.
///
/// The compiler finds out what that means only where it compares the grade with a contract, which the borrow
/// checker does not see.
pub struct Applied<L, G>(PhantomData<(L, G)>);

/// Takes the place of a [`Length`] in the description of a case, where the length is the number `N`.
pub struct Exact<N>(PhantomData<N>);

/// The slot of a call in the description of a case, where the arguments have the lengths `L`.
#[must_use]
pub const fn applied<L, G: Assume<L>, I>(_: Slot<G, I>) -> Slot<G::Output, I> {
    Slot::NEW
}

/// The grade of a call, for other lengths of the arguments.
pub trait Assume<L> {
    type Output;
}

impl<K, L, G> Assume<L> for Applied<K, G> {
    type Output = Applied<L, G>;
}

macro_rules! assumed {
    ($([$($parameter:ident)*] $grade:ty),* $(,)?) => {
        $(impl<$($parameter,)* L> Assume<L> for $grade { type Output = Self; })*
    };
}

assumed! {
    [] (),
    [H T] (H, T),
    [G H] Then<G, H>,
    [G] Optional<G>,
    [G H] AndThen<G, H>,
    [G H] OrElse<G, H>,
    [] Ungraded,
}

/// A list of labels whose bounds depend on lengths, which `L` states as far as they are known.
///
/// A shorter list means that the others are not known.
pub trait Measure<L> {
    type Output;
}

impl<L> Measure<L> for () {
    type Output = Self;
}

impl<E: ?Sized, B: Measure<L>, G: Measure<L>, L> Measure<L> for (Occurs<E, B>, G) {
    type Output = (Occurs<E, B::Output>, G::Output);
}

impl<N: Evaluate<L>, L> Measure<L> for Exactly<N> {
    type Output = Between<N::Least, N::Greatest>;
}

impl<N: Evaluate<L>, L> Measure<L> for AtMost<N> {
    type Output = Between<Times<0>, N::Greatest>;
}

impl<N: Evaluate<L>, L> Measure<L> for AtLeast<N> {
    type Output = Between<N::Least, WithoutLimit>;
}

impl<M: Evaluate<L>, N: Evaluate<L>, L> Measure<L> for Between<M, N> {
    type Output = Between<M::Least, N::Greatest>;
}

impl<L> Measure<L> for Unlimited {
    type Output = Self;
}

impl<S: Measure<L>, F: Measure<L>, L> Measure<L> for OnOutcome<S, F> {
    type Output = OnOutcome<S::Output, F::Output>;
}

/// A number that depends on lengths, as the range that is certain.
///
/// Both limits are the same if all lengths are known that matter. Others can be any number.
pub trait Evaluate<L> {
    type Least;
    type Greatest;
}

impl<L, const DIGIT: u8, T> Evaluate<L> for Times<DIGIT, T> {
    type Least = Self;
    type Greatest = Self;
}

impl<L> Evaluate<L> for WithoutLimit {
    type Least = Self;
    type Greatest = Self;
}

impl<L, C, T: Evaluate<L>> Evaluate<L> for Linear<C, T>
where
    C: Add<T::Least> + Add<T::Greatest>,
{
    type Least = Sum<C, T::Least>;
    type Greatest = Sum<C, T::Greatest>;
}

impl<L> Evaluate<L> for () {
    type Least = Times<0>;
    type Greatest = Times<0>;
}

impl<P, K: Repeat, T: Evaluate<()>> Evaluate<()> for Each<P, K, T>
where
    K::Output: Add<T::Greatest>,
{
    type Least = T::Least;
    type Greatest = Sum<K::Output, T::Greatest>;
}

impl<P, K: Repeat, T: Evaluate<L>, L> Evaluate<(Unmeasured, L)> for Each<P, K, T>
where
    K::Output: Add<T::Greatest>,
{
    type Least = T::Least;
    type Greatest = Sum<K::Output, T::Greatest>;
}

impl<P, K: PerElement<U>, T: Evaluate<L>, U, L> Evaluate<(Length<U>, L)> for Each<P, K, T>
where
    K::Least: Add<T::Least>,
    K::Greatest: Add<T::Greatest>,
{
    type Least = Sum<K::Least, T::Least>;
    type Greatest = Sum<K::Greatest, T::Greatest>;
}

impl<P, K: CountOf<N>, T: Evaluate<L>, N, L> Evaluate<(Exact<N>, L)> for Each<P, K, T>
where
    K::Output: Add<T::Least> + Add<T::Greatest>,
{
    type Least = Sum<K::Output, T::Least>;
    type Greatest = Sum<K::Output, T::Greatest>;
}

macro_rules! measured {
    ($([$first:ident] $grade:ty, $lengths:ty);* $(;)?) => {
        $(
            impl<C, $first, G: DeclaredIn<C, I>, I> DeclaredIn<C, (I,)> for $grade {}

            impl<S, M, I, $first, G: Measure<$lengths>> Charge<S, M, (I,)> for $grade
            where
                S: Reachable,
                G::Output: Charge<S, M, I>,
            {
                type Output = <G::Output as Charge<S, M, I>>::Output;
            }

            impl<S, C, I, $first, G: Measure<$lengths>> Repeated<S, C, (I,)> for $grade
            where
                S: Reachable,
                G::Output: Repeated<S, C, I>,
            {
                type Output = <G::Output as Repeated<S, C, I>>::Output;
            }

            impl<S, I, $first, G: Measure<$lengths>> Divide<S, (I,)> for $grade
            where
                S: Reachable,
                G::Output: Divide<S, I>,
            {
                type Output = <G::Output as Divide<S, I>>::Output;
            }

            impl<S, I, $first, G: Measure<$lengths>> Respects<S, (I,)> for $grade
            where
                G::Output: Respects<S, I>,
            {
            }

            impl<$first, G: Measure<$lengths>> Dependent for $grade
            where
                G::Output: Dependent,
            {
                type Outcomes = <G::Output as Dependent>::Outcomes;
            }
        )*
    };
}

measured! {
    [A] Depends<A, G>, ();
    [L] Applied<L, G>, L;
}
