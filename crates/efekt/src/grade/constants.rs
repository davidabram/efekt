//! Numbers that the value of a constant decides about.
//!
//! The macro sees `LIMIT`, and only the compiler knows what that is. On stable Rust, a constant can be an argument of
//! a type only if it has a primitive type, and nothing can calculate with such an argument. So the macro lets the
//! compiler evaluate one digit after the other, each of which becomes a part of a number. From there on, the number
//! is like any other one, and the value is the one that the constant has on the target.

use core::marker::PhantomData;

use super::count::{Compare, Equal, Less, Number, Subtract, Trim};
use super::iteration::{
    Again, Elements, Iterations, Never, Nonempty, Partly, Unknown, Visits, iterations,
};
use super::pieces::{Limit, Reduce};
use super::{Between, Linear, Times, WithoutLimit};

/// The number of digits that a constant can have. The parameters of [`Digits`] depend on it.
const DIGITS: u32 = 10;

const TOO_MANY: u8 = 10;

/// The value of each digit. The compiler evaluates many of them, and a table takes it less time than a power.
const PLACES: [u64; DIGITS as usize] = [
    1,
    10,
    100,
    1_000,
    10_000,
    100_000,
    1_000_000,
    10_000_000,
    100_000_000,
    1_000_000_000,
];

/// A digit of a constant in an iterator, beginning with the last one.
///
/// If there are too many of them, this returns no digit for the last one, and nothing is known about the number.
#[must_use]
pub const fn decimal(value: usize, position: u32) -> u8 {
    let value = value as u64;
    if value / 10 >= PLACES[9] {
        return if position == 0 { TOO_MANY } else { 0 };
    }
    (value / PLACES[position as usize] % 10) as u8
}

/// A digit of a constant in a contract, beginning with the last one.
///
/// # Panics
///
/// If there are too many of them. The compiler evaluates this, so that is an error.
#[must_use]
pub const fn declared(value: usize, position: u32) -> u8 {
    let digit = decimal(value, position);
    assert!(
        digit != TOO_MANY,
        "a constant in a contract can have up to 10 digits"
    );
    digit
}

/// `between(M, N)`, where the macro does not know whether `M` is at most `N`.
pub type Range<M, N> = <M as UpTo<N>>::Output;

pub trait UpTo<N> {
    type Output;
}

impl<M: Compare<N>, N> UpTo<N> for M
where
    M::Output: InOrder<M, N>,
{
    type Output = Between<M, N>;
}

/// How the limits of a range have to compare.
#[diagnostic::on_unimplemented(
    message = "`between` needs a first number that is not greater than the second one, but these are `{M}` and `{N}`",
    label = "no number of occurrences is in this range",
    note = "each slice can have any length, including 0"
)]
pub trait InOrder<M, N> {}

#[diagnostic::do_not_recommend]
impl<M, N> InOrder<M, N> for Less {}

#[diagnostic::do_not_recommend]
impl<M, N> InOrder<M, N> for Equal {}

/// The number with these digits, beginning with the last one.
pub type Digits<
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
> = <Times<D0, Times<D1, Times<D2, Times<D3, Times<D4, Upper<D5, D6, D7, D8, D9>>>>>> as Decimal>::Output;

type Upper<const D5: u8, const D6: u8, const D7: u8, const D8: u8, const D9: u8> =
    Times<D5, Times<D6, Times<D7, Times<D8, Times<D9>>>>>;

/// Digits that may have leading zeros, or that begin with [`TOO_MANY`].
pub trait Decimal {
    type Output;
}

impl<T> Decimal for Times<TOO_MANY, T> {
    type Output = TooMany;
}

/// A number with more digits than the compiler calculates with.
pub enum TooMany {}

/// `skip(N)`
pub struct Skipping<N>(PhantomData<N>);

/// `take(N)`
pub struct Taking<N>(PhantomData<N>);

/// `filter(..)` or `filter_map(..)`, which can leave out any element.
pub enum Choosing {}

/// A loop visits each of the elements.
pub enum Every {}

/// A loop visits no more than these elements.
pub enum Any {}

/// How often a loop runs over an iterator with `N` elements and these adapters, which are a list.
///
/// `P` is [`Every`], or [`Any`] if something before could have left out some of them.
pub trait Adapt<N, P> {
    type Output;
}

/// See [`Adapt`].
pub type Adapted<A, N, P> = <A as Adapt<N, P>>::Output;

impl<N: Repetitions> Adapt<N, Every> for () {
    type Output = N::Output;
}

impl<N: Repetitions> Adapt<N, Any> for ()
where
    N::Output: Possibly,
{
    type Output = <N::Output as Possibly>::Output;
}

impl<N, P, const DIGIT: u8, T, A> Adapt<N, P> for (Skipping<Times<DIGIT, T>>, A)
where
    N: Reduce<Times<DIGIT, T>>,
    A: Adapt<N::Output, P>,
{
    type Output = A::Output;
}

impl<N, P, const DIGIT: u8, T, A> Adapt<N, P> for (Taking<Times<DIGIT, T>>, A)
where
    N: Limit<Times<DIGIT, T>>,
    A: Adapt<N::Output, P>,
{
    type Output = A::Output;
}

impl<N, P, A: Adapt<N, Any>> Adapt<N, P> for (Skipping<TooMany>, A) {
    type Output = A::Output;
}

impl<N, P, A: Adapt<N, Any>> Adapt<N, P> for (Taking<TooMany>, A) {
    type Output = A::Output;
}

impl<N, P, A: Adapt<N, Any>> Adapt<N, P> for (Choosing, A) {
    type Output = A::Output;
}

/// A number of elements, as a number of iterations.
pub trait Repetitions {
    type Output;
}

impl Repetitions for WithoutLimit {
    type Output = Unknown;
}

impl Repetitions for Times<0> {
    type Output = Never;
}

impl<const DIGIT: u8, T> Repetitions for Times<0, Times<DIGIT, T>>
where
    Self: Subtract<Times<1>>,
{
    type Output = Again<<Self as Subtract<Times<1>>>::Output, Self>;
}

impl<C: Beginning<T>, T> Repetitions for Linear<C, T> {
    type Output = C::Output;
}

/// The number of iterations for this number of elements and those in `T`.
pub trait Beginning<T> {
    type Output;
}

impl<T> Beginning<T> for Times<0> {
    type Output = Elements<T>;
}

impl<const DIGIT: u8, X, T> Beginning<T> for Times<0, Times<DIGIT, X>>
where
    Self: Subtract<Times<1>>,
{
    type Output = Nonempty<Linear<<Self as Subtract<Times<1>>>::Output, T>, Linear<Self, T>>;
}

macro_rules! digits {
    ($($digit:literal)*) => {
        $(
            impl<T> Repetitions for Times<$digit, T>
            where
                Self: Subtract<Times<1>>,
            {
                type Output = Again<<Self as Subtract<Times<1>>>::Output, Self>;
            }

            impl<X, T> Beginning<T> for Times<$digit, X>
            where
                Self: Subtract<Times<1>>,
            {
                type Output =
                    Nonempty<Linear<<Self as Subtract<Times<1>>>::Output, T>, Linear<Self, T>>;
            }
        )*
    };
}

digits!(1 2 3 4 5 6 7 8 9);

macro_rules! decimals {
    ($($digit:literal)*) => {
        $(
            impl<T> Decimal for Times<$digit, T>
            where
                Self: Trim,
            {
                type Output = <Self as Trim>::Output;
            }
        )*
    };
}

decimals!(1 2 3 4 5 6 7 8 9);

impl<T: Trim> Decimal for Times<0, T>
where
    T::Output: Tenfold,
{
    type Output = <T::Output as Tenfold>::Output;
}

/// This number of tens as a number, where 0 tens are left out.
pub trait Tenfold {
    type Output;
}

impl Tenfold for () {
    type Output = Times<0>;
}

impl<const DIGIT: u8, T> Tenfold for Times<DIGIT, T>
where
    Times<0, Self>: Number,
{
    type Output = Times<0, Self>;
}

/// The same number of iterations, or fewer.
pub trait Possibly {
    type Output;
}

impl Possibly for Never {
    type Output = Self;
}

impl Possibly for Unknown {
    type Output = Self;
}

impl<M, N> Possibly for Again<M, N> {
    type Output = Partly<Self>;
}

impl<M, N> Possibly for Nonempty<M, N> {
    type Output = Partly<Self>;
}

impl<U> Possibly for Elements<U> {
    type Output = Partly<Self>;
}

/// Returns the iterator of a loop over some elements of a slice, and remembers the adapters that select them.
///
/// The constants in `A` have a meaning only where the loop is. Everything else is about the iterator without them,
/// as for [`visited`](super::iteration::visited).
#[inline(always)]
#[expect(
    clippy::inline_always,
    reason = "only the type of the iterator matters"
)]
pub fn selected<A, I: Visits>(iterator: I, _: Iterations<A>) -> I {
    iterator
}

/// How often a loop runs over a slice with `N` elements and the adapters that [`selected`] has remembered.
#[must_use]
pub const fn selection<N, A: Adapt<N, Every>>(_: Iterations<A>) -> Iterations<A::Output> {
    iterations()
}

#[cfg(test)]
mod tests {
    use super::*;

    type N1 = Times<1>;
    type N10 = Times<0, N1>;
    type N20 = Times<0, Times<2>>;

    /// Compiles only if both types are the same.
    fn same<T>(_: PhantomData<T>, _: PhantomData<T>) {}

    macro_rules! same {
        ($($left:ty = $right:ty),* $(,)?) => {
            $(same(PhantomData::<$left>, PhantomData::<$right>);)*
        };
    }

    macro_rules! decimal {
        ($number:expr) => {
            Digits<
                { decimal($number, 0) },
                { decimal($number, 1) },
                { decimal($number, 2) },
                { decimal($number, 3) },
                { decimal($number, 4) },
                { decimal($number, 5) },
                { decimal($number, 6) },
                { decimal($number, 7) },
                { decimal($number, 8) },
                { decimal($number, 9) },
            >
        };
    }

    #[test]
    fn a_constant_becomes_a_number() {
        same! {
            decimal!(0) = Times<0>,
            decimal!(7) = Times<7>,
            decimal!(20) = N20,
            decimal!(100) = Times<0, N10>,
            decimal!(1_203) = Times<3, Times<0, Times<2, N1>>>,
            decimal!(usize::MAX) = TooMany,
        }
    }

    #[test]
    fn adapters_apply_in_their_order() {
        type Skip<N, A = ()> = (Skipping<N>, A);
        type Take<N, A = ()> = (Taking<N>, A);
        same! {
            Adapted<Take<N10>, N20, Every> = Again<Times<9>>,
            Adapted<Skip<N10, Take<N1>>, N20, Every> = Again<Times<0>>,
            Adapted<Take<N10, Skip<N10>>, N20, Every> = Never,
            Adapted<(Choosing, Take<N10>), N20, Every> = Partly<Again<Times<9>>>,
            Adapted<Take<N10>, WithoutLimit, Any> = Partly<Again<Times<9>>>,
            Adapted<Skip<N10>, WithoutLimit, Any> = Unknown,
            Adapted<Take<TooMany>, N20, Every> = Partly<Again<Times<9, N1>>>,
            Adapted<Take<Times<0>>, WithoutLimit, Any> = Never,
        }
    }
}
