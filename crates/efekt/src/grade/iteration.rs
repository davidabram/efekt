//! How often a loop runs its body, and what has happened within and after it.
//!
//! The effects of a single iteration are known when the loop begins, because `#[effect]` describes
//! the body twice: first on its own, and then after all iterations that can precede it. So the
//! compiler multiplies once, no matter how many iterations there are.
//!
//! If nothing can leave the loop or skip a part of its body, the order of the iterations does not matter.
//! Then each operation in it counts as often as the loop runs, and there is no need to describe anything else.

use core::iter::{Enumerate, Filter, FilterMap, Rev, Skip, Take};
use core::marker::PhantomData;
use core::ops::{Range, RangeInclusive};

use super::arguments::Length;
use super::count::{
    Add, Compare, Equal, Increment, Less, Multiply, Ordering, Product, Repeat, Sum, Trim,
};
use super::flow::{Allows, Charge, LinkedTo, Nowhere, Once, Record, State, Tally, Unreachable};
use super::linear::{PerElement, PerIteration};
use super::{AndThen, Bound, Occurs, Optional, OrElse, Then, Times, WithoutLimit};

/// The body never runs.
pub enum Never {}

/// The body runs once, and then `M` more times, unless something leaves the loop. `N` is the sum.
pub struct Again<M, N = <M as Increment>::Output>(PhantomData<(M, N)>);

/// The body runs once for each element of a slice, unless something leaves the loop. `U` is the length of
/// the slice, which can be 0.
pub struct Elements<U>(PhantomData<U>);

/// The body runs once, and then `M` more times, where `M` depends on the length of a slice. `N` is the sum.
pub struct Nonempty<M, N>(PhantomData<(M, N)>);

/// The body runs at most as often as `C` says, and maybe never.
pub struct Partly<C>(PhantomData<C>);

/// The body runs any number of times.
pub enum Unknown {}

/// How often a loop runs its body, which the compiler infers from the iterator.
pub struct Iterations<C>(PhantomData<fn() -> C>);

impl<C> Iterations<C> {
    const NEW: Self = Self(PhantomData);
}

impl<C> Clone for Iterations<C> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<C> Copy for Iterations<C> {}

impl<C, N, V: LinkedTo<C>> LinkedTo<C> for (Iterations<N>, V) {
    const NEW: Self = (Iterations::NEW, V::NEW);
}

/// The number of iterations of a loop that states none.
pub const UNKNOWN: Iterations<Unknown> = Iterations::NEW;

/// The number of iterations `C`, which the macro knows.
#[must_use]
pub const fn iterations<C>() -> Iterations<C> {
    Iterations::NEW
}

/// The state in which nothing has occurred yet, or `Unreachable` if this one is.
#[must_use]
pub fn fresh<S: Fresh>(_: State<S>) -> State<S::Output> {
    State::NEW
}

/// A state whose labels can be counted from the beginning.
pub trait Fresh {
    type Output;
}

impl Fresh for Unreachable {
    type Output = Self;
}

impl Fresh for () {
    type Output = Self;
}

impl<L: ?Sized, B, Min, Max, T: Fresh> Fresh for (Tally<L, B, Min, Max>, T) {
    type Output = (Tally<L, B, Times<0>, Times<0>>, T::Output);
}

/// The states at the beginning of any iteration, and after a `for` that nothing else has left.
///
/// The arguments are the state before the loop, what a single iteration does if another one can follow, and
/// the number of iterations.
#[must_use]
pub fn repeat<S, D, C>(
    _: State<S>,
    _: State<D>,
    _: Iterations<C>,
) -> (State<S::Within>, State<S::Completed>)
where
    S: Loop<D, C>,
{
    (State::NEW, State::NEW)
}

/// The state after an operation that a loop repeats.
///
/// `C` is the number of iterations, or a pair of those for a loop and another one in it.
#[must_use]
pub fn after_each<S, G, I, C>(
    _: PhantomData<S>,
    _: C,
    _: PhantomData<fn() -> (G, I)>,
) -> State<G::Output>
where
    G: Repeated<S, C, I>,
{
    State::NEW
}

/// Like [`after_each`], and requires that the labels of the operation have not occurred more often than the
/// contract allows.
#[must_use]
pub fn spend_each<S, G, I, C>(
    _: PhantomData<S>,
    _: C,
    _: PhantomData<fn() -> (G, I)>,
) -> State<G::Output>
where
    G: Repeated<S, C, I>,
    G::Output: Allows<G, I>,
{
    State::NEW
}

/// A grade that can be added to the state `S` once for each of `C` iterations.
///
/// The compiler infers `I`, as for [`Charge`].
#[diagnostic::on_unimplemented(
    message = "cannot establish the effect count: ungraded operation inside a graded function",
    label = "nothing is known about the effects of this operation",
    note = "an effect has a grade if its function has `#[effects(...)]`, or if its signature states \
            a `Grade`",
    note = "a service method has a grade if the declaration of the service has `#[emits(...)]`",
    note = "`efekt::untracked(future)` states that a future performs no tracked effects"
)]
pub trait Repeated<S, C, I> {
    type Output;
}

impl<G, C> Repeated<Unreachable, C, Nowhere> for G {
    type Output = Unreachable;
}

impl<C> Repeated<(), C, ()> for () {
    type Output = ();
}

impl<H, T, C> Repeated<(H, T), C, ()> for () {
    type Output = (H, T);
}

impl<S, C, I, J, L, B, G> Repeated<S, C, (I, J)> for (Occurs<L, B>, G)
where
    L: ?Sized,
    B: Bound,
    C: Total<B::Min, B::Max>,
    S: Record<L, C::Least, C::Greatest, I>,
    G: Repeated<S::Output, C, J>,
{
    type Output = G::Output;
}

/// A state in which a loop can begin whose iterations do `D`.
pub trait Loop<D, C> {
    type Within;
    type Completed;
}

impl<D, C> Loop<D, C> for Unreachable {
    type Within = Self;
    type Completed = Self;
}

impl<D, C: Iterate<(), D>> Loop<D, C> for () {
    type Within = C::Within;
    type Completed = C::Completed;
}

impl<H, T, D, C: Iterate<(H, T), D>> Loop<D, C> for (H, T) {
    type Within = C::Within;
    type Completed = C::Completed;
}

/// A number of iterations that begin in the state `S` and do `D`.
///
/// If `D` is [`Unreachable`], no iteration can follow another one.
pub trait Iterate<S, D> {
    type Within;
    type Completed;
}

impl<S, D> Iterate<S, D> for Never {
    type Within = Unreachable;
    type Completed = S;
}

impl<S, M, N> Iterate<S, Unreachable> for Again<M, N> {
    type Within = S;
    type Completed = Unreachable;
}

impl<S, M, N> Iterate<S, Unreachable> for Nonempty<M, N> {
    type Within = S;
    type Completed = Unreachable;
}

impl<S> Iterate<S, Unreachable> for Unknown {
    type Within = S;
    type Completed = S;
}

impl<S, U> Iterate<S, Unreachable> for Elements<U> {
    type Within = S;
    type Completed = S;
}

impl<S, C> Iterate<S, Unreachable> for Partly<C> {
    type Within = S;
    type Completed = S;
}

impl<S, M, N> Iterate<S, ()> for Again<M, N> {
    type Within = S;
    type Completed = S;
}

impl<S, M, N> Iterate<S, ()> for Nonempty<M, N> {
    type Within = S;
    type Completed = S;
}

impl<S, U> Iterate<S, ()> for Elements<U> {
    type Within = S;
    type Completed = S;
}

impl<S, C> Iterate<S, ()> for Partly<C> {
    type Within = S;
    type Completed = S;
}

impl<S> Iterate<S, ()> for Unknown {
    type Within = S;
    type Completed = S;
}

impl<S: Accumulate<(H, T), Self>, M, N, H, T> Iterate<S, (H, T)> for Again<M, N> {
    type Within = S::Within;
    type Completed = S::Completed;
}

impl<S: Accumulate<(H, T), Self>, M, N, H, T> Iterate<S, (H, T)> for Nonempty<M, N> {
    type Within = S::Within;
    type Completed = S::Completed;
}

impl<S: Accumulate<(H, T), Self>, U, H, T> Iterate<S, (H, T)> for Elements<U> {
    type Within = S::Within;
    type Completed = S::Completed;
}

impl<S: Accumulate<(H, T), Self>, C, H, T> Iterate<S, (H, T)> for Partly<C> {
    type Within = S::Within;
    type Completed = S::Completed;
}

impl<S: Accumulate<(H, T), Self>, H, T> Iterate<S, (H, T)> for Unknown {
    type Within = S::Within;
    type Completed = S::Completed;
}

/// A list of labels to which `C` iterations can be added that each do `D`.
pub trait Accumulate<D, C> {
    type Within;
    type Completed;
}

impl<C> Accumulate<(), C> for () {
    type Within = Self;
    type Completed = Self;
}

impl<L, B, Min, Max, S, Least, Greatest, T, C> Accumulate<(Tally<L, B, Least, Greatest>, T), C>
    for (Tally<L, B, Min, Max>, S)
where
    L: ?Sized,
    S: Accumulate<T, C>,
    C: Total<Least, Greatest> + Previous<Greatest>,
    Min: Add<C::Least>,
    Max: Add<<C as Previous<Greatest>>::Output> + Add<C::Greatest>,
{
    type Within = (
        Tally<L, B, Min, Sum<Max, <C as Previous<Greatest>>::Output>>,
        S::Within,
    );
    type Completed = (
        Tally<L, B, Sum<Min, C::Least>, Sum<Max, C::Greatest>>,
        S::Completed,
    );
}

/// What several iterations do together, each of which does between `Min` and `Max`.
pub trait Total<Min, Max> {
    /// The least number in all iterations.
    type Least;
    /// The greatest number in all iterations.
    type Greatest;
}

/// The greatest number in all iterations before the last one, each of which does at most `Max`.
pub trait Previous<Max> {
    type Output;
}

impl<Min, Max> Total<Min, Max> for Never {
    type Least = Times<0>;
    type Greatest = Times<0>;
}

impl<M, N, Min: Multiply<N>, Max: Multiply<N>> Total<Min, Max> for Again<M, N> {
    type Least = Product<Min, N>;
    type Greatest = Product<Max, N>;
}

impl<M, N, Max: Multiply<M>> Previous<Max> for Again<M, N> {
    type Output = Product<Max, M>;
}

impl<U, Min: PerElement<U>, Max: PerElement<U>> Total<Min, Max> for Elements<U> {
    type Least = Min::Least;
    type Greatest = Max::Greatest;
}

impl<U, Max: PerElement<U>> Previous<Max> for Elements<U> {
    type Output = Max::Previous;
}

impl<M, N, Min: PerIteration<N>, Max: PerIteration<N>> Total<Min, Max> for Nonempty<M, N> {
    type Least = Min::Least;
    type Greatest = Max::Greatest;
}

impl<M, N, Max: PerIteration<M>> Previous<Max> for Nonempty<M, N> {
    type Output = Max::Greatest;
}

impl<C: Total<Min, Max>, Min, Max> Total<Min, Max> for Partly<C> {
    type Least = Times<0>;
    type Greatest = C::Greatest;
}

impl<C: Previous<Max>, Max> Previous<Max> for Partly<C> {
    type Output = C::Output;
}

impl<Min, Max: Repeat> Total<Min, Max> for Unknown {
    type Least = Times<0>;
    type Greatest = Max::Output;
}

impl<Max: Repeat> Previous<Max> for Unknown {
    type Output = Max::Output;
}

impl<C: Total<Min, Max>, Min, Max> Total<Min, Max> for Iterations<C> {
    type Least = C::Least;
    type Greatest = C::Greatest;
}

/// A loop around another one.
impl<Outer, Inner, Min, Max> Total<Min, Max> for (Outer, Inner)
where
    Inner: Total<Min, Max>,
    Outer: Total<Inner::Least, Inner::Greatest>,
{
    type Least = Outer::Least;
    type Greatest = Outer::Greatest;
}

/// A list of labels to which `C` iterations can be added that each do `D`, if nothing leaves the loop.
pub trait Complete<D, C> {
    type Completed;
}

impl<C> Complete<(), C> for () {
    type Completed = Self;
}

impl<L, B, Min, Max, S, Least, Greatest, T, C> Complete<(Tally<L, B, Least, Greatest>, T), C>
    for (Tally<L, B, Min, Max>, S)
where
    L: ?Sized,
    S: Complete<T, C>,
    C: Total<Least, Greatest>,
    Min: Add<C::Least>,
    Max: Add<C::Greatest>,
{
    type Completed = (
        Tally<L, B, Sum<Min, C::Least>, Sum<Max, C::Greatest>>,
        S::Completed,
    );
}

macro_rules! sequences {
    ($($grade:ident)*) => {
        $(
            impl<S, C, I, J, G, H> Repeated<S, C, (I, J)> for $grade<G, H>
            where
                S: Fresh,
                Self: Charge<S::Output, Once, (I, J)>,
                S: Complete<<Self as Charge<S::Output, Once, (I, J)>>::Output, C>,
            {
                type Output = S::Completed;
            }
        )*
    };
}

sequences!(Then AndThen OrElse);

impl<S, C, I, G> Repeated<S, C, (I,)> for Optional<G>
where
    S: Fresh,
    Self: Charge<S::Output, Once, (I,)>,
    S: Complete<<Self as Charge<S::Output, Once, (I,)>>::Output, C>,
{
    type Output = S::Completed;
}

/// Returns the iterator of a loop, and remembers that it has `C` elements.
///
/// `L` is the greatest literal in the range, which has to fit into its type. Otherwise, a crate that
/// allows `overflowing_literals` could turn `0..300` into the 44 iterations of a `u8`.
pub fn counted<C, L, I: Countable<L>>(iterator: I, _: Iterations<C>) -> I {
    iterator
}

/// Returns the iterator of a loop that visits each element of a slice once, and remembers that.
///
/// The macro only passes `items`, `items.iter()` and `0..items.len()` for a variable of the type `&[T]`, and
/// adapters that keep the number of elements. The methods of a slice come before those of any trait for such a
/// variable, whatever is in scope.
pub fn iterated<I: Visits, U>(iterator: I, _: Length<U>, _: Iterations<Elements<U>>) -> I {
    iterator
}

/// Like [`iterated`], where the description knows the number of iterations already.
#[inline(always)]
#[expect(
    clippy::inline_always,
    reason = "only the type of the iterator matters"
)]
pub fn visited<I: Visits>(iterator: I) -> I {
    iterator
}

/// An iterator over the elements of a slice or over their positions, or over some of them.
pub trait Visits {}

impl<T> Visits for &[T] {}

impl<T> Visits for core::slice::Iter<'_, T> {}

impl Visits for Range<usize> {}

impl<I: Visits> Visits for Enumerate<I> {}

impl<I: Visits, F> Visits for Filter<I, F> {}

impl<I: Visits, F> Visits for FilterMap<I, F> {}

impl<I: Visits> Visits for Rev<I> {}

impl<I: Visits> Visits for Skip<I> {}

impl<I: Visits> Visits for Take<I> {}

/// An iterator whose length can be told from the way in which it is written.
///
/// There is no need to implement this trait.
pub trait Countable<L> {}

impl<T: Integer, L> Countable<L> for Range<T>
where
    L: Compare<T::Max>,
    Ordering<L, T::Max>: Fits<T>,
{
}

impl<T: Integer, L> Countable<L> for RangeInclusive<T>
where
    L: Compare<T::Max>,
    Ordering<L, T::Max>: Fits<T>,
{
}

impl<T, L, const N: usize> Countable<L> for [T; N] {}

/// How a literal compares with the greatest number of the type `T`.
#[diagnostic::on_unimplemented(
    message = "cannot establish the number of iterations: a bound of this range is too large for \
               `{T}`"
)]
pub trait Fits<T> {}

impl<T> Fits<T> for Less {}

impl<T> Fits<T> for Equal {}

/// A type of integers.
pub trait Integer {
    /// The greatest number. The macro uses no literal that is too large for 64 bits.
    type Max;
}

macro_rules! integers {
    ($($(#[$condition:meta])* $integer:ty = $max:ty),* $(,)?) => {
        $($(#[$condition])* impl Integer for $integer { type Max = $max; })*
    };
}

/// 65,535
type U16 = Times<5, Times<3, Times<5, Times<5, Times<6>>>>>;
/// 32,767
type I16 = Times<7, Times<6, Times<7, Times<2, Times<3>>>>>;
/// 4,294,967,295
type U32 = Times<
    5,
    Times<9, Times<2, Times<7, Times<6, Times<9, Times<4, Times<9, Times<2, Times<4>>>>>>>>>,
>;
/// 2,147,483,647
type I32 = Times<
    7,
    Times<4, Times<6, Times<3, Times<8, Times<4, Times<7, Times<4, Times<1, Times<2>>>>>>>>>,
>;

integers! {
    u8 = Times<5, Times<5, Times<2>>>,
    i8 = Times<7, Times<2, Times<1>>>,
    u16 = U16,
    i16 = I16,
    u32 = U32,
    i32 = I32,
    u64 = WithoutLimit,
    i64 = WithoutLimit,
    u128 = WithoutLimit,
    i128 = WithoutLimit,
    #[cfg(target_pointer_width = "16")]
    usize = U16,
    #[cfg(target_pointer_width = "16")]
    isize = I16,
    #[cfg(target_pointer_width = "32")]
    usize = U32,
    #[cfg(target_pointer_width = "32")]
    isize = I32,
    #[cfg(target_pointer_width = "64")]
    usize = WithoutLimit,
    #[cfg(target_pointer_width = "64")]
    isize = WithoutLimit,
}

/// A digit of a number of iterations that a constant determines.
///
/// The digit at the position 0 is the last one. For a number `n` this returns the digits of `n - 1`,
/// and `NEVER` or `TOO_MANY` as the last one if there is no such number, or if it is too long.
#[must_use]
pub const fn digit(iterations: u128, position: u32) -> u8 {
    let Some(repetitions) = iterations.checked_sub(1) else {
        return if position == 0 { NEVER } else { 0 };
    };
    if repetitions >= 10_u128.pow(DIGITS) {
        return if position == 0 { TOO_MANY } else { 0 };
    }
    (repetitions / 10_u128.pow(position) % 10) as u8
}

/// The number of digits that a constant can have. The parameters of [`Counted`] depend on it.
const DIGITS: u32 = 10;

const NEVER: u8 = 10;
const TOO_MANY: u8 = 11;

/// The number of iterations with these digits, beginning with the last one, as [`digit`] returns them.
pub type Counted<
    const D0: u8,
    const D1: u8,
    const D2: u8,
    const D3: u8,
    const D4: u8,
    const D5: u8,
    const D6: u8,
    const D7: u8,
    const D8: u8,
    const D9: u8,
> = <Times<D0, Times<D1, Times<D2, Times<D3, Times<D4, Upper<D5, D6, D7, D8, D9>>>>>> as Count>::Output;

type Upper<const D5: u8, const D6: u8, const D7: u8, const D8: u8, const D9: u8> =
    Times<D5, Times<D6, Times<D7, Times<D8, Times<D9>>>>>;

/// Digits that may have leading zeros, or that begin with [`NEVER`] or [`TOO_MANY`].
pub trait Count {
    type Output;
}

impl<T> Count for Times<NEVER, T> {
    type Output = Never;
}

impl<T> Count for Times<TOO_MANY, T> {
    type Output = Unknown;
}

macro_rules! digits {
    ($($digit:literal)*) => {
        $(
            impl<T: Trim> Count for Times<$digit, T>
            where
                Times<$digit, T::Output>: Increment,
            {
                type Output = Again<Times<$digit, T::Output>>;
            }
        )*
    };
}

digits!(0 1 2 3 4 5 6 7 8 9);

#[cfg(test)]
mod tests {
    use super::super::flow::Slot;
    use super::*;

    macro_rules! counted {
        ($number:expr) => {
            Slot::<
                Counted<
                    { digit($number, 0) },
                    { digit($number, 1) },
                    { digit($number, 2) },
                    { digit($number, 3) },
                    { digit($number, 4) },
                    { digit($number, 5) },
                    { digit($number, 6) },
                    { digit($number, 7) },
                    { digit($number, 8) },
                    { digit($number, 9) },
                >,
            >::NEW
        };
    }

    #[test]
    fn a_constant_becomes_a_number() {
        let _: Slot<Never> = counted!(0);
        let _: Slot<Again<Times<0>>> = counted!(1);
        let _: Slot<Again<Times<9>>> = counted!(10);
        let _: Slot<Again<Times<0, Times<1>>>> = counted!(11);
        let _: Slot<Again<Times<0, Times<0, Times<1>>>>> = counted!(101);
        let _: Slot<Again<Times<9, Upper<9, 9, 9, 9, 9>>>> = counted!(1_000_000);
        let _: Slot<Unknown> = counted!(10_000_000_001);
        let _: Slot<Unknown> = counted!(u128::MAX);
    }
}
