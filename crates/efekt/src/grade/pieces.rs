//! Arithmetic with lengths of which not every element counts the same, as in `items.len().min(10)`.
//!
//! A length counts once for each of its elements. So a number that depends on a length is a list of what the
//! elements count, in order: [`First<N, K, R>`](First) says `K` for each of the first `N`, and `R` for those
//! after them. That makes every operation one on the elements, which needs no case distinctions:
//!
//! | Number | Elements |
//! |---|---|
//! | `n.min(10)` | 1 for the first 10, then 0 |
//! | `n.saturating_sub(10)` | 0 for the first 10, then 1 |
//! | Both together | 1 for all of them, which is `n` |
//!
//! There is one way to write each list: no piece is empty, and two pieces next to each other are different. The
//! comparison does not rely on that, but everything is shorter.
//!
//! The size of a list depends on the number of its pieces, and never on `N` or `K`.

use core::marker::PhantomData;

use super::count::{
    Add, Compare, Equal, Greater, Increment, Less, Max, Min, Multiply, Number, Ordering, Product,
    Repeat, Select, Subtract, Sum,
};
use super::linear::{And, Unordered};
use super::{Each, First, Linear, Times, WithoutLimit};

impl<N: Number, K: Number, R: Number> Number for First<N, K, R> {}

/// A number of elements that each count `K`, in front of the list `R`.
pub trait Piece<K, R> {
    type Output;
}

pub type Joined<N, K, R> = <N as Piece<K, R>>::Output;

impl<K, R> Piece<K, R> for Times<0> {
    type Output = R;
}

impl<const DIGIT: u8, T, K, R> Piece<K, R> for Times<0, Times<DIGIT, T>>
where
    R: Continue<Self, K>,
{
    type Output = R::Output;
}

/// A list after `N` elements that each count `K`.
pub trait Continue<N, K> {
    type Output;
}

impl<N, K, const DIGIT: u8, T> Continue<N, K> for Times<DIGIT, T>
where
    Self: Compare<K>,
    Ordering<Self, K>: Extend<N, K, Self, Self>,
{
    type Output = <Ordering<Self, K> as Extend<N, K, Self, Self>>::Output;
}

impl<N, K, M, J, R> Continue<N, K> for First<M, J, R>
where
    J: Compare<K>,
    N: Add<M>,
    Ordering<J, K>: Extend<N, K, Self, First<Sum<N, M>, J, R>>,
{
    type Output = <Ordering<J, K> as Extend<N, K, Self, First<Sum<N, M>, J, R>>>::Output;
}

/// `LONGER` if the elements after the first `N` count the same, and otherwise another piece in front of `R`.
pub trait Extend<N, K, R, Longer> {
    type Output;
}

impl<N, K, R, Longer> Extend<N, K, R, Longer> for Equal {
    type Output = Longer;
}

impl<N, K, R, Longer> Extend<N, K, R, Longer> for Less {
    type Output = First<N, K, R>;
}

impl<N, K, R, Longer> Extend<N, K, R, Longer> for Greater {
    type Output = First<N, K, R>;
}

/// The first `N` elements of two lists, which count `K` and `J`, and the lists after them.
pub struct Aligned<N, K, J, R, Q>(PhantomData<(N, K, J, R, Q)>);

/// Divides two lists so that their first pieces have the same length.
pub trait Align<F, G> {
    type Output;
}

impl<N, K, R, M, J, Q> Align<First<N, K, R>, First<M, J, Q>> for Equal {
    type Output = Aligned<N, K, J, R, Q>;
}

impl<N, K, R, M: Subtract<N>, J, Q> Align<First<N, K, R>, First<M, J, Q>> for Less {
    type Output = Aligned<N, K, J, R, First<M::Output, J, Q>>;
}

impl<N: Subtract<M>, K, R, M, J, Q> Align<First<N, K, R>, First<M, J, Q>> for Greater {
    type Output = Aligned<M, K, J, First<N::Output, K, R>, Q>;
}

/// What an operation makes of two numbers.
pub trait Operation<K, J> {
    type Output;
}

pub enum Added {}
pub enum Lesser {}
pub enum Larger {}

impl<K: Add<J>, J> Operation<K, J> for Added {
    type Output = K::Output;
}

impl<K: Compare<J>, J> Operation<K, J> for Lesser
where
    K::Output: Select<K, J>,
{
    type Output = Min<K, J>;
}

impl<K: Compare<J>, J> Operation<K, J> for Larger
where
    K::Output: Select<K, J>,
{
    type Output = Max<K, J>;
}

/// The list in which each element counts what `O` makes of both lists.
pub trait Combine<G, O> {
    type Output;
}

impl<const DIGIT: u8, T, const OTHER: u8, U, O> Combine<Times<OTHER, U>, O> for Times<DIGIT, T>
where
    O: Operation<Self, Times<OTHER, U>>,
{
    type Output = O::Output;
}

impl<N, K, R, const DIGIT: u8, T, O> Combine<Times<DIGIT, T>, O> for First<N, K, R>
where
    O: Operation<K, Times<DIGIT, T>>,
    R: Combine<Times<DIGIT, T>, O>,
    N: Piece<O::Output, R::Output>,
{
    type Output = N::Output;
}

impl<N, K, R, const DIGIT: u8, T, O> Combine<First<N, K, R>, O> for Times<DIGIT, T>
where
    First<N, K, R>: Combine<Self, Swapped<O>>,
{
    type Output = <First<N, K, R> as Combine<Self, Swapped<O>>>::Output;
}

/// The same operation with its numbers in the other order.
///
/// If a list has not been inferred yet, an implementation for a number could always be needed once more, for the rest
/// of that list. So each of them belongs to the list, and the compiler waits until it knows that.
pub struct Swapped<O>(PhantomData<O>);

impl<K, J, O: Operation<J, K>> Operation<K, J> for Swapped<O> {
    type Output = O::Output;
}

impl<N, K, R, M, J, Q, O> Combine<First<M, J, Q>, O> for First<N, K, R>
where
    N: Compare<M>,
    N::Output: Align<Self, First<M, J, Q>>,
    <N::Output as Align<Self, First<M, J, Q>>>::Output: Fold<O>,
{
    type Output = <<N::Output as Align<Self, First<M, J, Q>>>::Output as Fold<O>>::Output;
}

pub trait Fold<O> {
    type Output;
}

impl<N, K, J, R, Q, O> Fold<O> for Aligned<N, K, J, R, Q>
where
    O: Operation<K, J>,
    R: Combine<Q, O>,
    N: Piece<O::Output, R::Output>,
{
    type Output = N::Output;
}

impl<N, K, R, const DIGIT: u8, T> Add<Times<DIGIT, T>> for First<N, K, R>
where
    Self: Combine<Times<DIGIT, T>, Added>,
{
    type Output = <Self as Combine<Times<DIGIT, T>, Added>>::Output;
}

impl<N, K, R, M, J, Q> Add<First<M, J, Q>> for First<N, K, R>
where
    Self: Combine<First<M, J, Q>, Added>,
{
    type Output = <Self as Combine<First<M, J, Q>, Added>>::Output;
}

/// The other digits follow from [`Increment`].
impl<N, K, R, T> Add<First<N, K, R>> for Times<0, T>
where
    First<N, K, R>: Add<Self>,
{
    type Output = Sum<First<N, K, R>, Self>;
}

impl<N, K: Increment, R: Increment> Increment for First<N, K, R> {
    type Output = First<N, K::Output, R::Output>;
}

impl<N, K, R, const DIGIT: u8, T> Multiply<Times<DIGIT, T>> for First<N, K, R>
where
    K: Multiply<Times<DIGIT, T>>,
    R: Multiply<Times<DIGIT, T>>,
    N: Piece<K::Output, R::Output>,
{
    type Output = N::Output;
}

/// The sum for the greatest length, if there is one.
impl<N: Multiply<K>, K, R: Repeat> Repeat for First<N, K, R>
where
    N::Output: Add<R::Output>,
{
    type Output = Sum<N::Output, R::Output>;
}

/// This number without another one, or 0 if the other one is greater.
pub trait Without<N> {
    type Output;
}

pub type Rest<M, N> = <M as Without<N>>::Output;

impl<const DIGIT: u8, T, const OTHER: u8, U> Without<Times<OTHER, U>> for Times<DIGIT, T>
where
    Self: Compare<Times<OTHER, U>>,
    Ordering<Self, Times<OTHER, U>>: Difference<Self, Times<OTHER, U>>,
{
    type Output = <Ordering<Self, Times<OTHER, U>> as Difference<Self, Times<OTHER, U>>>::Output;
}

impl<N> Without<N> for WithoutLimit {
    type Output = Self;
}

pub trait Difference<M, N> {
    type Output;
}

impl<M, N> Difference<M, N> for Less {
    type Output = Times<0>;
}

impl<M, N> Difference<M, N> for Equal {
    type Output = Times<0>;
}

impl<M: Subtract<N>, N> Difference<M, N> for Greater {
    type Output = M::Output;
}

/// One list is greater than the other one by `OVER` at most, and less by `UNDER` at most, for all lengths.
///
/// The lengths are independent of each other, so these numbers can be added. At the length 0 both lists are the
/// same, so neither of them is negative.
pub struct Apart<Over, Under>(PhantomData<(Over, Under)>);

/// By how much a list can be greater than another one, and by how much less.
pub trait Differ<G> {
    type Over;
    type Under;
}

impl<const DIGIT: u8, T, const OTHER: u8, U> Differ<Times<OTHER, U>> for Times<DIGIT, T>
where
    Self: Compare<Times<OTHER, U>>,
    Ordering<Self, Times<OTHER, U>>: Growth,
{
    type Over = <Ordering<Self, Times<OTHER, U>> as Growth>::Over;
    type Under = <Ordering<Self, Times<OTHER, U>> as Growth>::Under;
}

/// By how much a number can exceed another one if each element adds a difference like this.
pub trait Growth {
    type Over;
    type Under;
}

impl Growth for Less {
    type Over = Times<0>;
    type Under = WithoutLimit;
}

impl Growth for Equal {
    type Over = Times<0>;
    type Under = Times<0>;
}

impl Growth for Greater {
    type Over = WithoutLimit;
    type Under = Times<0>;
}

impl<N, K, R, const DIGIT: u8, T> Differ<Times<DIGIT, T>> for First<N, K, R>
where
    Aligned<N, K, Times<DIGIT, T>, R, Times<DIGIT, T>>: Exceed,
{
    type Over = <Aligned<N, K, Times<DIGIT, T>, R, Times<DIGIT, T>> as Exceed>::Over;
    type Under = <Aligned<N, K, Times<DIGIT, T>, R, Times<DIGIT, T>> as Exceed>::Under;
}

impl<N, K, R, const DIGIT: u8, T> Differ<First<N, K, R>> for Times<DIGIT, T>
where
    First<N, K, R>: Differ<Self>,
{
    type Over = <First<N, K, R> as Differ<Self>>::Under;
    type Under = <First<N, K, R> as Differ<Self>>::Over;
}

impl<N, K, R, M, J, Q> Differ<First<M, J, Q>> for First<N, K, R>
where
    N: Compare<M>,
    N::Output: Align<Self, First<M, J, Q>>,
    <N::Output as Align<Self, First<M, J, Q>>>::Output: Exceed,
{
    type Over = <<N::Output as Align<Self, First<M, J, Q>>>::Output as Exceed>::Over;
    type Under = <<N::Output as Align<Self, First<M, J, Q>>>::Output as Exceed>::Under;
}

/// The same as [`Differ`] for lists with first pieces of the same length.
///
/// Within a piece, the difference only grows or only shrinks. So it is greatest at one of its ends. With the
/// greatest difference `d` after the piece, which is never negative, that is `n * k - n * j + d` or 0.
pub trait Exceed {
    type Over;
    type Under;
}

impl<N, K, J, R, Q> Exceed for Aligned<N, K, J, R, Q>
where
    R: Differ<Q>,
    N: Multiply<K> + Multiply<J>,
    Product<N, K>: Add<R::Over>,
    Product<N, J>: Add<R::Under>,
    Sum<Product<N, K>, R::Over>: Without<Product<N, J>>,
    Sum<Product<N, J>, R::Under>: Without<Product<N, K>>,
{
    type Over = Rest<Sum<Product<N, K>, R::Over>, Product<N, J>>;
    type Under = Rest<Sum<Product<N, J>, R::Under>, Product<N, K>>;
}

impl<N, K, R, const DIGIT: u8, T> Compare<Times<DIGIT, T>> for First<N, K, R>
where
    Self: Differ<Times<DIGIT, T>>,
{
    type Output =
        Apart<<Self as Differ<Times<DIGIT, T>>>::Over, <Self as Differ<Times<DIGIT, T>>>::Under>;
}

impl<N, K, R, const DIGIT: u8, T> Compare<First<N, K, R>> for Times<DIGIT, T>
where
    Self: Differ<First<N, K, R>>,
{
    type Output =
        Apart<<Self as Differ<First<N, K, R>>>::Over, <Self as Differ<First<N, K, R>>>::Under>;
}

impl<N, K, R, M, J, Q> Compare<First<M, J, Q>> for First<N, K, R>
where
    Self: Differ<First<M, J, Q>>,
{
    type Output =
        Apart<<Self as Differ<First<M, J, Q>>>::Over, <Self as Differ<First<M, J, Q>>>::Under>;
}

impl<Over, Under> And<Equal> for Apart<Over, Under> {
    type Output = Self;
}

impl<Over, Under> And<Less> for Apart<Over, Under> {
    type Output = Apart<Over, WithoutLimit>;
}

impl<Over, Under> And<Greater> for Apart<Over, Under> {
    type Output = Apart<WithoutLimit, Under>;
}

impl<Over, Under> And<Unordered> for Apart<Over, Under> {
    type Output = Unordered;
}

impl<Over, Under> And<Apart<Over, Under>> for Less {
    type Output = Apart<Over, WithoutLimit>;
}

impl<Over, Under> And<Apart<Over, Under>> for Greater {
    type Output = Apart<WithoutLimit, Under>;
}

impl<O1: Add<O2>, U1: Add<U2>, O2, U2> And<Apart<O2, U2>> for Apart<O1, U1> {
    type Output = Apart<O1::Output, U1::Output>;
}

/// The bounds of a range that covers both lists.
impl<Over, Under, K, J> Select<K, J> for Apart<Over, Under>
where
    K: Combine<J, Lesser> + Combine<J, Larger>,
{
    type Min = <K as Combine<J, Lesser>>::Output;
    type Max = <K as Combine<J, Larger>>::Output;
}

/// How `M` and `N` compare if each of them gets another part, and these parts compare like this.
pub trait Decide<M, N> {
    type Output;
}

impl<M: Compare<N>, N> Decide<M, N> for Equal {
    type Output = M::Output;
}

impl<M: Compare<N>, N> Decide<M, N> for Less
where
    M::Output: And<Self>,
{
    type Output = <M::Output as And<Self>>::Output;
}

impl<M: Compare<N>, N> Decide<M, N> for Greater
where
    M::Output: And<Self>,
{
    type Output = <M::Output as And<Self>>::Output;
}

impl<M, N> Decide<M, N> for Unordered {
    type Output = Self;
}

impl<M, N, Over, Under> Decide<M, N> for Apart<Over, Under>
where
    M: Add<Over> + Compare<Sum<N, Under>>,
    N: Add<Under>,
    Sum<M, Over>: Compare<N>,
    Ordering<Sum<M, Over>, N>: Unless<Ordering<M, Sum<N, Under>>>,
{
    type Output = <Ordering<Sum<M, Over>, N> as Unless<Ordering<M, Sum<N, Under>>>>::Output;
}

/// The ordering of two numbers. This is the one of the first number plus what it can have in addition, and `O` the
/// one of the second number with its addition.
pub trait Unless<O> {
    type Output;
}

macro_rules! decisions {
    ($($first:ident $second:ident => $output:ident),* $(,)?) => {
        $(impl Unless<$second> for $first { type Output = $output; })*
    };
}

decisions! {
    Less Less => Less,
    Equal Less => Less,
    Less Equal => Equal,
    Equal Equal => Equal,
    Less Greater => Equal,
    Equal Greater => Equal,
    Greater Less => Unordered,
    Greater Equal => Greater,
    Greater Greater => Greater,
}

/// What the first `C` elements of a list count together, and the list after them.
pub trait Cut<C> {
    type Before;
    type After;
}

impl<const DIGIT: u8, T, C> Cut<C> for Times<DIGIT, T>
where
    Self: Multiply<C>,
{
    type Before = Product<Self, C>;
    type After = Self;
}

impl<N, K, R, C> Cut<C> for First<N, K, R>
where
    C: Compare<N>,
    C::Output: CutAt<C, N, K, R>,
{
    type Before = <C::Output as CutAt<C, N, K, R>>::Before;
    type After = <C::Output as CutAt<C, N, K, R>>::After;
}

pub trait CutAt<C, N, K, R> {
    type Before;
    type After;
}

impl<C: Multiply<K>, N: Subtract<C>, K, R> CutAt<C, N, K, R> for Less {
    type Before = C::Output;
    type After = First<N::Output, K, R>;
}

impl<C: Multiply<K>, N, K, R> CutAt<C, N, K, R> for Equal {
    type Before = C::Output;
    type After = R;
}

impl<C: Subtract<N>, N: Multiply<K>, K, R: Cut<C::Output>> CutAt<C, N, K, R> for Greater
where
    N::Output: Add<R::Before>,
{
    type Before = Sum<N::Output, R::Before>;
    type After = R::After;
}

/// What the elements of a slice with `C` elements count together, if this list says what each of them counts.
///
/// `C` can depend on a length as well.
pub trait CountOf<C> {
    type Output;
}

impl<const DIGIT: u8, T, C> CountOf<C> for Times<DIGIT, T>
where
    Self: Multiply<C>,
{
    type Output = Product<Self, C>;
}

impl<N, K, R, const DIGIT: u8, T> CountOf<Times<DIGIT, T>> for First<N, K, R>
where
    Self: Cut<Times<DIGIT, T>>,
{
    type Output = <Self as Cut<Times<DIGIT, T>>>::Before;
}

impl<N, K, R, C, T> CountOf<Linear<C, T>> for First<N, K, R>
where
    Self: Cut<C>,
    T: Follow<<Self as Cut<C>>::After>,
{
    type Output = Linear<<Self as Cut<C>>::Before, T::Output>;
}

/// The elements of a slice in terms of the length that decides how many there are.
///
/// Each of these elements counts what `F` says for its position. That needs a list in which an element counts
/// once or never, and in which those that count come first. There is no implementation for any other one.
pub trait Follow<F> {
    type Output;
}

impl<F> Follow<F> for () {
    type Output = Self;
}

impl<F, L, K: Choose<F>, T: Follow<F>> Follow<F> for Each<L, K, T> {
    type Output = Each<L, K::Output, T::Output>;
}

pub trait Choose<F> {
    type Output;
}

impl<F> Choose<F> for Times<0> {
    type Output = Self;
}

impl<F> Choose<F> for Times<1> {
    type Output = F;
}

impl<F, N> Choose<F> for First<N, Times<1>, Times<0>>
where
    F: Take<N>,
{
    type Output = F::Output;
}

/// The same list, in which only the first `N` elements count.
pub trait Take<N> {
    type Output;
}

impl<const DIGIT: u8, T, N> Take<N> for Times<DIGIT, T>
where
    N: Piece<Self, Times<0>>,
{
    type Output = N::Output;
}

impl<M, K, R, N> Take<N> for First<M, K, R>
where
    M: Compare<N> + Without<N>,
    Ordering<M, N>: Select<M, N>,
    N: Without<M>,
    R: Take<Rest<N, M>>,
    Min<M, N>: Piece<K, R::Output>,
{
    type Output = Joined<Min<M, N>, K, R::Output>;
}

/// This number, or `N` if it is greater.
pub trait Limit<N> {
    type Output;
}

/// See [`Limit`].
pub type Limited<M, N> = <M as Limit<N>>::Output;

/// This number without `N`, or 0 if `N` is greater.
pub trait Reduce<N> {
    type Output;
}

/// See [`Reduce`].
pub type Reduced<M, N> = <M as Reduce<N>>::Output;

impl<const DIGIT: u8, T, N> Limit<N> for Times<DIGIT, T>
where
    Self: Compare<N>,
    Ordering<Self, N>: Select<Self, N>,
{
    type Output = Min<Self, N>;
}

impl<N> Limit<N> for WithoutLimit {
    type Output = N;
}

impl<C, T, N> Limit<N> for Linear<C, T>
where
    C: Compare<N>,
    C::Output: Select<C, N>,
    N: Without<C>,
    T: LimitTerms<Rest<N, C>>,
{
    type Output = Linear<Min<C, N>, T::Output>;
}

impl<const DIGIT: u8, T, N> Reduce<N> for Times<DIGIT, T>
where
    Self: Without<N>,
{
    type Output = Rest<Self, N>;
}

impl<N> Reduce<N> for WithoutLimit {
    type Output = Self;
}

impl<C, T, N> Reduce<N> for Linear<C, T>
where
    C: Without<N>,
    N: Without<C>,
    T: ReduceTerms<Rest<N, C>>,
{
    type Output = Linear<Rest<C, N>, T::Output>;
}

/// The first `N` of the elements that count. No more than one of the lengths may have any.
pub trait LimitTerms<N> {
    type Output;
}

impl<N> LimitTerms<N> for () {
    type Output = Self;
}

impl<L, K: LimitEach<N>, T: LimitTerms<N>, N> LimitTerms<N> for Each<L, K, T> {
    type Output = Each<L, K::Output, T::Output>;
}

/// The elements that count, without the first `N`. No more than one of the lengths may have any.
pub trait ReduceTerms<N> {
    type Output;
}

impl<N> ReduceTerms<N> for () {
    type Output = Self;
}

impl<L, K: ReduceEach<N>, T: ReduceTerms<N>, N> ReduceTerms<N> for Each<L, K, T> {
    type Output = Each<L, K::Output, T::Output>;
}

/// A list in which each element counts once or never. There is no implementation for any other one, because the
/// limit could then be in the middle of an element.
#[diagnostic::on_unimplemented(
    message = "`min` and `saturating_sub` with a constant need a length that counts once",
    note = "write `items.len().min(LIMIT) * 2` instead of `(items.len() * 2).min(LIMIT)`"
)]
pub trait LimitEach<N> {
    type Output;
}

impl<N> LimitEach<N> for Times<0> {
    type Output = Self;
}

impl<N: Piece<Self, Times<0>>> LimitEach<N> for Times<1> {
    type Output = N::Output;
}

impl<M: Piece<Times<0>, R::Output>, R: LimitEach<N>, N> LimitEach<N> for First<M, Times<0>, R> {
    type Output = M::Output;
}

impl<M, R, N> LimitEach<N> for First<M, Times<1>, R>
where
    M: Compare<N>,
    M::Output: Select<M, N>,
    N: Without<M>,
    R: LimitEach<Rest<N, M>>,
    Min<M, N>: Piece<Times<1>, R::Output>,
{
    type Output = Joined<Min<M, N>, Times<1>, R::Output>;
}

#[diagnostic::on_unimplemented(
    message = "`min` and `saturating_sub` with a constant need a length that counts once",
    note = "write `items.len().min(LIMIT) * 2` instead of `(items.len() * 2).min(LIMIT)`"
)]
pub trait ReduceEach<N> {
    type Output;
}

impl<N> ReduceEach<N> for Times<0> {
    type Output = Self;
}

impl<N: Piece<Times<0>, Self>> ReduceEach<N> for Times<1> {
    type Output = N::Output;
}

impl<M: Piece<Times<0>, R::Output>, R: ReduceEach<N>, N> ReduceEach<N> for First<M, Times<0>, R> {
    type Output = M::Output;
}

impl<M, R, N> ReduceEach<N> for First<M, Times<1>, R>
where
    M: Compare<N> + Without<N>,
    Ordering<M, N>: Select<M, N>,
    N: Without<M>,
    R: ReduceEach<Rest<N, M>>,
    Rest<M, N>: Piece<Times<1>, R::Output>,
    Min<M, N>: Piece<Times<0>, Joined<Rest<M, N>, Times<1>, R::Output>>,
{
    type Output = Joined<Min<M, N>, Times<0>, Joined<Rest<M, N>, Times<1>, R::Output>>;
}

macro_rules! digits {
    ($($digit:literal)*) => {
        $(
            impl<T, K, R: Continue<Self, K>> Piece<K, R> for Times<$digit, T> {
                type Output = R::Output;
            }
        )*
    };
}

digits!(1 2 3 4 5 6 7 8 9);

#[cfg(test)]
mod tests {
    use super::super::arguments::{Evaluate, Exact};
    use super::*;

    /// Numbers that are types as numbers that are values, by a definition of its own.
    trait Value {
        const VALUE: u64;
    }

    impl Value for () {
        const VALUE: u64 = 0;
    }

    impl<const DIGIT: u8, T: Value> Value for Times<DIGIT, T> {
        const VALUE: u64 = DIGIT as u64 + 10 * T::VALUE;
    }

    /// What the elements of a slice with this length count together.
    trait Count {
        fn count(length: u64) -> u64;
    }

    impl<const DIGIT: u8, T: Value> Count for Times<DIGIT, T> {
        fn count(length: u64) -> u64 {
            length * Self::VALUE
        }
    }

    impl<N: Value, K: Value, R: Count> Count for First<N, K, R> {
        fn count(length: u64) -> u64 {
            length.min(N::VALUE) * K::VALUE + R::count(length.saturating_sub(N::VALUE))
        }
    }

    enum A {}
    enum B {}

    /// A number for two lengths.
    trait Evaluated {
        fn at(a: u64, b: u64) -> u64;
    }

    impl<const DIGIT: u8, T: Value> Evaluated for Times<DIGIT, T> {
        fn at(_: u64, _: u64) -> u64 {
            Self::VALUE
        }
    }

    impl<C: Value, K: Count, J: Count> Evaluated for Linear<C, Each<A, K, Each<B, J>>> {
        fn at(a: u64, b: u64) -> u64 {
            C::VALUE + K::count(a) + J::count(b)
        }
    }

    trait Verdict {
        /// Whether the first number is at most the other one, and whether it is at least that.
        const VERDICT: (bool, bool);
    }

    impl Verdict for Less {
        const VERDICT: (bool, bool) = (true, false);
    }

    impl Verdict for Equal {
        const VERDICT: (bool, bool) = (true, true);
    }

    impl Verdict for Greater {
        const VERDICT: (bool, bool) = (false, true);
    }

    impl Verdict for Unordered {
        const VERDICT: (bool, bool) = (false, false);
    }

    type N0 = Times<0>;
    type N1 = Times<1>;
    type N2 = Times<2>;
    type N3 = Times<3>;
    type N5 = Times<5>;
    type N7 = Times<7>;
    type N10 = Times<0, N1>;
    type N12 = Times<2, N1>;

    /// `C` and a number of both lengths.
    type Of<C, K, J = N0> = Linear<C, Each<A, K, Each<B, J>>>;
    type Until<N, K = N1> = First<N, K, N0>;
    type After<N, K = N1> = First<N, N0, K>;

    const LENGTHS: core::ops::Range<u64> = 0..30;

    /// Compares two numbers, adds them and covers both, and does the same with the values for many lengths.
    fn check<M, N>()
    where
        M: Evaluated + Compare<N> + Add<N>,
        N: Evaluated,
        Sum<M, N>: Evaluated,
        Ordering<M, N>: Verdict + Select<M, N>,
        Min<M, N>: Evaluated,
        Max<M, N>: Evaluated,
    {
        let mut verdict = (true, true);
        for (a, b) in LENGTHS.flat_map(|a| LENGTHS.map(move |b| (a, b))) {
            let (m, n) = (M::at(a, b), N::at(a, b));
            verdict = (verdict.0 && m <= n, verdict.1 && m >= n);
            assert_eq!(Sum::<M, N>::at(a, b), m + n);
            assert!(Min::<M, N>::at(a, b) <= m.min(n));
            assert!(Max::<M, N>::at(a, b) >= m.max(n));
        }
        assert_eq!(<Ordering<M, N> as Verdict>::VERDICT, verdict);
    }

    macro_rules! check {
        ($([$($left:ty),* $(,)?] with $right:tt)*) => {
            $(check!(@ [$($left),*] $right);)*
        };
        (@ [$($left:ty),*] $right:tt) => { $(check!(@@ $left, $right);)* };
        (@@ $left:ty, [$($right:ty),* $(,)?]) => { $(check::<$left, $right>();)* };
    }

    #[test]
    fn numbers_compare_and_add_like_their_values() {
        check! {
            [
                Of<N0, Until<N10>>,
                Of<N0, Until<N10, N2>>,
                Of<N1, Until<N5>>,
                Of<N0, After<N5>>,
                Of<N3, After<N10, N2>>,
                Of<N0, First<N5, N0, Until<N10>>>,
                Of<N0, First<N5, N2, First<N3, N0, N1>>>,
                Of<N0, Until<N10>, Until<N5>>,
            ] with [
                N10,
                Times<9>,
                Times<0, N2>,
                Of<N0, N1>,
                Of<N0, N1, N1>,
                Of<N5, N1>,
                Of<N0, Until<N10>>,
                Of<N0, Until<N5>, Until<N10>>,
                Of<N2, Until<N12>>,
                Of<N0, After<N5>>,
                Of<N0, After<N10>, N1>,
                Of<N0, First<N5, N0, Until<N10>>>,
                Of<N1, First<N5, N2, First<N3, N0, N1>>>,
            ]
            [N0, N10, Of<N0, N1>, Of<N3, N2, N1>] with [
                Of<N0, Until<N10>>,
                Of<N0, After<N5>>,
                Of<N1, First<N5, N2, First<N3, N0, N1>>, Until<N2>>,
            ]
        }
    }

    /// Compares `min` and `saturating_sub` with those of the values.
    fn limit<M, N>()
    where
        M: Evaluated + Limit<N> + Reduce<N>,
        N: Value,
        <M as Limit<N>>::Output: Evaluated,
        <M as Reduce<N>>::Output: Evaluated,
    {
        for (a, b) in LENGTHS.flat_map(|a| LENGTHS.map(move |b| (a, b))) {
            let value = M::at(a, b);
            assert_eq!(<M as Limit<N>>::Output::at(a, b), value.min(N::VALUE));
            assert_eq!(
                <M as Reduce<N>>::Output::at(a, b),
                value.saturating_sub(N::VALUE)
            );
        }
    }

    macro_rules! limit {
        ($($number:ty),* $(,)?) => {
            $(
                limit::<$number, N0>();
                limit::<$number, N2>();
                limit::<$number, N5>();
                limit::<$number, N7>();
                limit::<$number, N10>();
                limit::<$number, Times<5, N1>>();
            )*
        };
    }

    #[test]
    fn constants_limit_and_reduce_numbers() {
        limit! {
            N0,
            N7,
            Of<N0, N1>,
            Of<N3, N0, N1>,
            Of<N0, Until<N7>>,
            Of<N3, Until<N7>>,
            Of<N0, After<N5>>,
            Of<N7, N0, After<N2>>,
            Of<N0, First<N5, N0, Until<N7>>>,
            Of<N1, First<N3, N0, First<N2, N1, First<N2, N0, N1>>>>,
        }
    }

    /// Compares a contract for an argument with this length with the value for it.
    fn call<K, N>()
    where
        K: Count,
        N: Evaluated,
        Linear<N1, Each<A, K>>: Evaluate<(Exact<N>, ())>,
        <Linear<N1, Each<A, K>> as Evaluate<(Exact<N>, ())>>::Least: Evaluated,
        <Linear<N1, Each<A, K>> as Evaluate<(Exact<N>, ())>>::Greatest: Evaluated,
    {
        for (a, b) in LENGTHS.flat_map(|a| LENGTHS.map(move |b| (a, b))) {
            let expected = 1 + K::count(N::at(a, b));
            assert_eq!(
                <Linear<N1, Each<A, K>> as Evaluate<(Exact<N>, ())>>::Least::at(a, b),
                expected
            );
            assert_eq!(
                <Linear<N1, Each<A, K>> as Evaluate<(Exact<N>, ())>>::Greatest::at(a, b),
                expected
            );
        }
    }

    macro_rules! call {
        ($($factor:ty),* $(,)?) => {
            $(
                call::<$factor, N0>();
                call::<$factor, N5>();
                call::<$factor, N12>();
                call::<$factor, Of<N0, N1>>();
                call::<$factor, Of<N0, N0, N1>>();
                call::<$factor, Of<N3, N1>>();
                call::<$factor, Of<N5, N0, N1>>();
                call::<$factor, Of<N12, N1>>();
                call::<$factor, Of<N0, Until<N3>>>();
                call::<$factor, Of<N2, Until<Times<9>>>>();
                call::<$factor, Of<N10, N0, Until<N12>>>();
            )*
        };
    }

    #[test]
    fn a_caller_replaces_the_length_of_an_argument() {
        call! {
            N2,
            Until<N5>,
            After<N5, N2>,
            First<N5, N0, Until<N7>>,
            First<N2, N1, First<N3, N0, First<N5, N2, N1>>>,
        }
    }

    /// Compiles only if both types are the same.
    fn same<T>(_: PhantomData<T>, _: PhantomData<T>) {}

    #[test]
    fn there_is_one_way_to_write_a_list() {
        same(
            PhantomData::<Sum<Until<N10>, After<N10>>>,
            PhantomData::<N1>,
        );
        same(
            PhantomData::<Sum<Until<N10>, Until<N10>>>,
            PhantomData::<Until<N10, N2>>,
        );
        same(PhantomData::<Product<Until<N10>, N0>>, PhantomData::<N0>);
        same(
            PhantomData::<<Of<N0, After<N3>> as Reduce<N2>>::Output>,
            PhantomData::<Of<N0, After<N5>>>,
        );
        same(
            PhantomData::<<Of<N0, Until<N10>> as Reduce<N3>>::Output>,
            PhantomData::<Of<N0, First<N3, N0, Until<N7>>>>,
        );
    }
}
