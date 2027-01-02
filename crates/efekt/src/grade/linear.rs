//! Arithmetic with numbers that depend on the lengths of slices.
//!
//! [`Linear<C, T, D>`](Linear) is `C + T - D`, where `T` lists how often each length counts. All lengths
//! are independent of each other and can be 0, so one number is at most another one for all slices exactly
//! if that holds for the constants, and for the factors of each length.
//!
//! `D` is only needed within a loop over a slice. Its `n` iterations contain `n - 1` that are complete, and
//! nothing but the loop itself tells that `n` is not 0. There, `C + T` is never less than `D`.
//!
//! All lists in the same function have the same labels in the same order. Each function has labels of its
//! own, so numbers of different functions cannot be mixed up.

use super::count::{
    Add, Compare, Equal, Greater, Increment, Less, Max, Min, Multiply, Number, Ordering, Product,
    Repeat, Select, Shift, Subtract, Sum,
};
use super::pieces::Decide;
use super::{Each, First, Linear, Times, WithoutLimit};

impl<C: Number, T: Terms> Number for Linear<C, T> {}

/// How often each length counts.
pub trait Terms {
    /// The same lengths, none of which counts.
    type Zero;
}

impl Terms for () {
    type Zero = Self;
}

impl<L, K: Number, T: Terms> Terms for Each<L, K, T> {
    type Zero = Each<L, Times<0>, T::Zero>;
}

impl<C: Increment, T, D> Increment for Linear<C, T, D> {
    type Output = Linear<C::Output, T, D>;
}

impl<X, C, T, D> Add<Linear<C, T, D>> for Times<0, X>
where
    Self: Add<C>,
{
    type Output = Linear<Sum<Self, C>, T, D>;
}

impl<C, T, D, const DIGIT: u8, X> Add<Times<DIGIT, X>> for Linear<C, T, D>
where
    C: Add<Times<DIGIT, X>>,
{
    type Output = Linear<Sum<C, Times<DIGIT, X>>, T, D>;
}

impl<C, T, D> Add<WithoutLimit> for Linear<C, T, D> {
    type Output = WithoutLimit;
}

impl<C1, T1, D1, C2, T2, D2> Add<Linear<C2, T2, D2>> for Linear<C1, T1, D1>
where
    C1: Add<C2>,
    T1: AddTerms<T2>,
    D1: Add<D2>,
{
    type Output = Linear<Sum<C1, C2>, T1::Output, Sum<D1, D2>>;
}

/// The sum of the factors of each length.
pub trait AddTerms<T> {
    type Output;
}

impl AddTerms<()> for () {
    type Output = Self;
}

impl<L, K1, T1, K2, T2> AddTerms<Each<L, K2, T2>> for Each<L, K1, T1>
where
    K1: Add<K2>,
    T1: AddTerms<T2>,
{
    type Output = Each<L, Sum<K1, K2>, T1::Output>;
}

impl<C: Shift, T: Shift, D: Shift> Shift for Linear<C, T, D> {
    type Output = Linear<C::Output, T::Output, D::Output>;
}

impl Shift for () {
    type Output = Self;
}

impl<L, K: Shift, T: Shift> Shift for Each<L, K, T> {
    type Output = Each<L, K::Output, T::Output>;
}

/// Nothing is known about the number of iterations, and some of them can do something.
impl<C, T, D> Repeat for Linear<C, T, D> {
    type Output = WithoutLimit;
}

/// The greatest sum for lengths that are not known, if there is one.
impl Repeat for () {
    type Output = Times<0>;
}

impl<L, K: Repeat, T: Repeat> Repeat for Each<L, K, T>
where
    K::Output: Add<T::Output>,
{
    type Output = Sum<K::Output, T::Output>;
}

/// Neither number is at most the other one for all lengths.
pub struct Unordered;

/// The ordering of two numbers, of which one part compares like this and the other one like `O`.
pub trait And<O> {
    type Output;
}

impl<O> And<O> for Equal {
    type Output = O;
}

impl<O> And<O> for Unordered {
    type Output = Self;
}

macro_rules! orderings {
    ($($left:ident & $right:ident = $both:ident),* $(,)?) => {
        $(impl And<$right> for $left { type Output = $both; })*
    };
}

orderings! {
    Less & Less = Less,
    Less & Equal = Less,
    Less & Greater = Unordered,
    Less & Unordered = Unordered,
    Greater & Greater = Greater,
    Greater & Equal = Greater,
    Greater & Less = Unordered,
    Greater & Unordered = Unordered,
}

impl<C1, T1, D1, C2, T2, D2> Compare<Linear<C2, T2, D2>> for Linear<C1, T1, D1>
where
    C1: Add<D2>,
    C2: Add<D1>,
    T1: Compare<T2>,
    T1::Output: Decide<Sum<C1, D2>, Sum<C2, D1>>,
{
    type Output = <T1::Output as Decide<Sum<C1, D2>, Sum<C2, D1>>>::Output;
}

impl<L, K1, T1, K2, T2> Compare<Each<L, K2, T2>> for Each<L, K1, T1>
where
    K1: Compare<K2>,
    T1: Compare<T2>,
    Ordering<K1, K2>: And<Ordering<T1, T2>>,
{
    type Output = <Ordering<K1, K2> as And<Ordering<T1, T2>>>::Output;
}

impl<C, T: Terms, D, const DIGIT: u8, X> Compare<Linear<C, T, D>> for Times<DIGIT, X>
where
    Linear<Self, T::Zero>: Compare<Linear<C, T, D>>,
{
    type Output = Ordering<Linear<Self, T::Zero>, Linear<C, T, D>>;
}

impl<C, T: Terms, D, const DIGIT: u8, X> Compare<Times<DIGIT, X>> for Linear<C, T, D>
where
    Self: Compare<Linear<Times<DIGIT, X>, T::Zero>>,
{
    type Output = Ordering<Self, Linear<Times<DIGIT, X>, T::Zero>>;
}

impl<C, T, D> Compare<WithoutLimit> for Linear<C, T, D> {
    type Output = Less;
}

impl<C, T, D> Compare<Linear<C, T, D>> for WithoutLimit {
    type Output = Greater;
}

/// Neither number covers the other one, so the range gets wider than both of them.
impl<M: Envelope<N>, N> Select<M, N> for Unordered {
    type Min = M::Min;
    type Max = M::Max;
}

/// The greatest number that is at most both others, and the least one that is at least both, for all lengths.
///
/// The range between `n` and `m` is from 0 to `n + m`, because no number of this kind is their maximum.
pub trait Envelope<N> {
    type Min;
    type Max;
}

impl<C1, T1, D1, C2, T2, D2> Envelope<Linear<C2, T2, D2>> for Linear<C1, T1, D1>
where
    C1: Add<D2>,
    C2: Add<D1>,
    D1: Add<D2>,
    T1: Envelope<T2>,
    Sum<C1, D2>: Compare<Sum<C2, D1>>,
    Ordering<Sum<C1, D2>, Sum<C2, D1>>: Select<Sum<C1, D2>, Sum<C2, D1>>,
{
    type Min = Linear<Min<Sum<C1, D2>, Sum<C2, D1>>, T1::Min, Sum<D1, D2>>;
    type Max = Linear<Max<Sum<C1, D2>, Sum<C2, D1>>, T1::Max, Sum<D1, D2>>;
}

impl<C, T: Terms, D, const DIGIT: u8, X> Envelope<Linear<C, T, D>> for Times<DIGIT, X>
where
    Linear<Self, T::Zero>: Envelope<Linear<C, T, D>>,
{
    type Min = <Linear<Self, T::Zero> as Envelope<Linear<C, T, D>>>::Min;
    type Max = <Linear<Self, T::Zero> as Envelope<Linear<C, T, D>>>::Max;
}

impl<C, T: Terms, D, const DIGIT: u8, X> Envelope<Times<DIGIT, X>> for Linear<C, T, D>
where
    Self: Envelope<Linear<Times<DIGIT, X>, T::Zero>>,
{
    type Min = <Self as Envelope<Linear<Times<DIGIT, X>, T::Zero>>>::Min;
    type Max = <Self as Envelope<Linear<Times<DIGIT, X>, T::Zero>>>::Max;
}

impl Envelope<()> for () {
    type Min = Self;
    type Max = Self;
}

impl<L, K1, T1, K2, T2> Envelope<Each<L, K2, T2>> for Each<L, K1, T1>
where
    K1: Compare<K2>,
    T1: Envelope<T2>,
    Ordering<K1, K2>: Select<K1, K2>,
{
    type Min = Each<L, Min<K1, K2>, T1::Min>;
    type Max = Each<L, Max<K1, K2>, T1::Max>;
}

impl<C: Multiply<N>, T: Scale<N>, D: Multiply<N>, N> Multiply<N> for Linear<C, T, D> {
    type Output = Linear<Product<C, N>, T::Output, Product<D, N>>;
}

/// Every factor multiplied by `N`.
pub trait Scale<N> {
    type Output;
}

impl<N> Scale<N> for () {
    type Output = Self;
}

impl<L, K: Multiply<N>, T: Scale<N>, N> Scale<N> for Each<L, K, T> {
    type Output = Each<L, Product<K, N>, T::Output>;
}

/// This number for each element of a slice, whose length is `U`.
///
/// The product of two lengths is not linear. So if this number depends on a length itself, only its
/// constant counts for the least number, and [`Together`] for the greatest one.
pub trait PerElement<U> {
    /// At least this number in all elements.
    type Least;
    /// At most this number in all elements but one.
    type Previous;
    /// At most this number in all elements.
    type Greatest;
}

impl<U> PerElement<U> for Times<0> {
    type Least = Self;
    type Previous = Self;
    type Greatest = Self;
}

impl<U: Scale<Self>, N, K, R> PerElement<U> for First<N, K, R> {
    type Least = Linear<Times<0>, U::Output>;
    type Previous = Linear<Times<0>, U::Output>;
    type Greatest = Linear<Times<0>, U::Output>;
}

impl<U> PerElement<U> for WithoutLimit {
    type Least = Times<0>;
    type Previous = Self;
    type Greatest = Self;
}

impl<U: Scale<Self>, const DIGIT: u8, X> PerElement<U> for Times<0, Times<DIGIT, X>> {
    type Least = Linear<Times<0>, U::Output>;
    type Previous = Linear<Times<0>, U::Output, Self>;
    type Greatest = Linear<Times<0>, U::Output>;
}

impl<U, C, T, D> PerElement<U> for Linear<C, T, D>
where
    C: PerElement<U>,
    T: Repeat,
    T::Output: Together<T, U>,
    D: Settle<C>,
    D::Output: PerElement<U>,
    C::Previous: Add<<T::Output as Together<T, U>>::Previous>,
    C::Greatest: Add<<T::Output as Together<T, U>>::Output>,
{
    type Least = <D::Output as PerElement<U>>::Least;
    type Previous = Sum<C::Previous, <T::Output as Together<T, U>>::Previous>;
    type Greatest = Sum<C::Greatest, <T::Output as Together<T, U>>::Output>;
}

/// A limit for the product of the lengths `T` with the length `U`, where this is the greatest sum for `T`.
///
/// It is linear if one of them has a limit.
pub trait Together<T, U> {
    /// The limit for all elements but one.
    type Previous;
    type Output;
}

impl<T, U> Together<T, U> for Times<0> {
    type Previous = Self;
    type Output = Self;
}

impl<T, U: Scale<Self>, const DIGIT: u8, X> Together<T, U> for Times<0, Times<DIGIT, X>> {
    type Previous = Linear<Times<0>, U::Output, Self>;
    type Output = Linear<Times<0>, U::Output>;
}

impl<T, U: Repeat> Together<T, U> for WithoutLimit
where
    U::Output: Multiple<T>,
{
    type Previous = <U::Output as Multiple<T>>::Previous;
    type Output = <U::Output as Multiple<T>>::Output;
}

/// The lengths `T` this many times.
pub trait Multiple<T> {
    /// One time less, or never if this is 0.
    type Previous;
    type Output;
}

impl<T> Multiple<T> for WithoutLimit {
    type Previous = Self;
    type Output = Self;
}

impl<T> Multiple<T> for Times<0> {
    type Previous = Self;
    type Output = Self;
}

impl<T, const DIGIT: u8, X> Multiple<T> for Times<0, Times<DIGIT, X>>
where
    Self: Subtract<Times<1>>,
    T: Scale<Self> + Scale<<Self as Subtract<Times<1>>>::Output>,
{
    type Previous = Linear<Times<0>, <T as Scale<<Self as Subtract<Times<1>>>::Output>>::Output>;
    type Output = Linear<Times<0>, <T as Scale<Self>>::Output>;
}

/// This number for each of `N` iterations, where `N` depends on the length of a slice and is not 0.
///
/// As for [`PerElement`], the product of two lengths has no greatest number.
pub trait PerIteration<N> {
    /// At least this number in all iterations.
    type Least;
    /// At most this number in all iterations.
    type Greatest;
}

impl<N, const DIGIT: u8, X> PerIteration<N> for Times<DIGIT, X>
where
    Self: Multiply<N>,
{
    type Least = Product<Self, N>;
    type Greatest = Product<Self, N>;
}

impl<N> PerIteration<N> for WithoutLimit {
    type Least = Times<0>;
    type Greatest = Self;
}

impl<N, U, C, T, D> PerIteration<Linear<N, U>> for Linear<C, T, D>
where
    C: Multiply<Linear<N, U>>,
    T: Repeat,
    T::Output: Iterated<T, N, U>,
    D: Settle<C>,
    D::Output: Multiply<Linear<N, U>>,
    C::Output: Add<<T::Output as Iterated<T, N, U>>::Output>,
{
    type Least = Product<D::Output, Linear<N, U>>;
    type Greatest = Sum<C::Output, <T::Output as Iterated<T, N, U>>::Output>;
}

/// The same as [`Together`] for `N + U` iterations.
pub trait Iterated<T, N, U> {
    type Output;
}

impl<T, N, U> Iterated<T, N, U> for Times<0> {
    type Output = Self;
}

impl<T, N, U, const DIGIT: u8, X> Iterated<T, N, U> for Times<0, Times<DIGIT, X>>
where
    N: Multiply<Self>,
    U: Scale<Self>,
{
    type Output = Linear<N::Output, U::Output>;
}

impl<T, N, U: Repeat> Iterated<T, N, U> for WithoutLimit
where
    N: Add<U::Output>,
    N::Output: Multiple<T>,
{
    type Output = <N::Output as Multiple<T>>::Output;
}

/// A number that is at most `C` minus this one, which is exact if this one is 0.
pub trait Settle<C> {
    type Output;
}

impl<C> Settle<C> for Times<0> {
    type Output = C;
}

impl<C, const DIGIT: u8, X> Settle<C> for Times<0, Times<DIGIT, X>> {
    type Output = Times<0>;
}

macro_rules! digits {
    ($($digit:literal)*) => {
        $(
            impl<U: Scale<Self>, X> PerElement<U> for Times<$digit, X> {
                type Least = Linear<Times<0>, U::Output>;
                type Previous = Linear<Times<0>, U::Output, Self>;
                type Greatest = Linear<Times<0>, U::Output>;
            }

            impl<C, X> Settle<C> for Times<$digit, X> {
                type Output = Times<0>;
            }

            impl<T, U: Scale<Self>, X> Together<T, U> for Times<$digit, X> {
                type Previous = Linear<Times<0>, U::Output, Self>;
                type Output = Linear<Times<0>, U::Output>;
            }

            impl<T, X> Multiple<T> for Times<$digit, X>
            where
                Self: Subtract<Times<1>>,
                T: Scale<Self> + Scale<<Self as Subtract<Times<1>>>::Output>,
            {
                type Previous =
                    Linear<Times<0>, <T as Scale<<Self as Subtract<Times<1>>>::Output>>::Output>;
                type Output = Linear<Times<0>, <T as Scale<Self>>::Output>;
            }

            impl<T, N: Multiply<Self>, U: Scale<Self>, X> Iterated<T, N, U> for Times<$digit, X> {
                type Output = Linear<N::Output, U::Output>;
            }
        )*
    };
}

digits!(1 2 3 4 5 6 7 8 9);

#[cfg(test)]
mod tests {
    use core::marker::PhantomData;

    use super::*;

    enum A {}
    enum B {}

    type N0 = Times<0>;
    type N1 = Times<1>;
    type N2 = Times<2>;
    type N3 = Times<3>;
    type N5 = Times<5>;
    type N12 = Times<2, Times<1>>;

    /// `C + M * a + N * b - D`
    type Of<C, M, N, D = N0> = Linear<C, Each<A, M, Each<B, N>>, D>;
    type UnitA = Each<A, N1, Each<B, N0>>;
    type UnitB = Each<A, N0, Each<B, N1>>;

    /// Compiles only if both types are the same.
    fn same<T>(_: PhantomData<T>, _: PhantomData<T>) {}

    macro_rules! same {
        ($($left:ty = $right:ty),* $(,)?) => {
            $(same(PhantomData::<$left>, PhantomData::<$right>);)*
        };
    }

    #[test]
    fn numbers_are_added_to_lengths() {
        same! {
            Sum<Of<N1, N2, N0>, N2> = Of<N3, N2, N0>,
            Sum<N2, Of<N1, N2, N0>> = Of<N3, N2, N0>,
            Sum<N0, Of<N1, N2, N0>> = Of<N1, N2, N0>,
            Sum<N12, Of<N3, N1, N1>> = Of<Times<5, N1>, N1, N1>,
            Sum<Of<N1, N2, N0>, Of<N2, N1, N5>> = Of<N3, N3, N5>,
            Sum<Of<N1, N2, N0, N1>, N1> = Of<N2, N2, N0, N1>,
            Sum<Of<N1, N2, N0>, WithoutLimit> = WithoutLimit,
            Sum<WithoutLimit, Of<N1, N2, N0>> = WithoutLimit,
        }
    }

    #[test]
    fn lengths_are_multiplied_by_numbers() {
        same! {
            Product<N2, Of<N1, N3, N0>> = Of<N2, Times<6>, N0>,
            Product<N12, Of<N1, N1, N0, N1>> = Of<N12, N12, N0, N12>,
            Product<N0, Of<N1, N3, N0>> = N0,
        }
    }

    #[test]
    fn an_order_holds_for_all_lengths() {
        same! {
            Ordering<Of<N0, N1, N0>, Of<N0, N1, N0>> = Equal,
            Ordering<Of<N0, N1, N0>, Of<N1, N1, N0>> = Less,
            Ordering<Of<N0, N1, N0>, Of<N0, N2, N0>> = Less,
            Ordering<Of<N1, N2, N0>, Of<N2, N3, N0>> = Less,
            Ordering<N0, Of<N0, N1, N0>> = Less,
            Ordering<Of<N0, N1, N0>, N0> = Greater,
            Ordering<Of<N1, N1, N0>, Of<N0, N1, N0>> = Greater,
            Ordering<Of<N0, N2, N0>, Of<N0, N1, N0>> = Greater,
            Ordering<N1, Of<N0, N1, N0>> = Unordered,
            Ordering<Of<N0, N1, N0>, Of<N0, N0, N1>> = Unordered,
            Ordering<Of<N0, N1, N1>, Of<N0, N1, N0>> = Greater,
            Ordering<Of<N1, N1, N0, N1>, Of<N0, N1, N0>> = Equal,
            Ordering<Of<N2, N1, N0, N1>, Of<N0, N1, N0>> = Greater,
            Ordering<Of<N5, N5, N5>, WithoutLimit> = Less,
            Ordering<WithoutLimit, Of<N5, N5, N5>> = Greater,
        }
    }

    #[test]
    fn a_range_covers_both_numbers_for_all_lengths() {
        same! {
            Max<Of<N0, N1, N0>, N0> = Of<N0, N1, N0>,
            Min<Of<N0, N1, N0>, N0> = N0,
            Max<Of<N0, N1, N0>, N1> = Of<N1, N1, N0>,
            Min<Of<N0, N1, N0>, N1> = Of<N0, N0, N0>,
            Max<Of<N0, N1, N0>, Of<N0, N0, N1>> = Of<N0, N1, N1>,
            Min<Of<N0, N1, N0>, Of<N0, N0, N1>> = Of<N0, N0, N0>,
            Max<N2, Of<N1, N1, N0, N1>> = Of<N3, N1, N0, N1>,
        }
    }

    #[test]
    fn a_loop_multiplies_with_the_length() {
        same! {
            <N0 as PerElement<UnitA>>::Greatest = N0,
            <N2 as PerElement<UnitA>>::Least = Of<N0, N2, N0>,
            <N2 as PerElement<UnitB>>::Previous = Of<N0, N0, N2, N2>,
            <Of<N1, N1, N0> as PerElement<UnitB>>::Least = Of<N0, N0, N1>,
            <Of<N1, N1, N0> as PerElement<UnitB>>::Greatest = WithoutLimit,
            <Of<N2, N0, N0> as PerElement<UnitB>>::Greatest = Of<N0, N0, N2>,
            <Of<N2, N0, N0, N1> as PerElement<UnitB>>::Least = N0,
            <Of<N2, N0, N0, N1> as PerElement<UnitB>>::Greatest = Of<N0, N0, N2>,
            <WithoutLimit as PerElement<UnitB>>::Least = N0,
            <WithoutLimit as PerElement<UnitB>>::Greatest = WithoutLimit,
        }
    }

    /// `b` times `1 + min(a, 3)`, or `min(b, 3)` times `1 + a`.
    #[test]
    fn one_of_two_lengths_needs_a_limit() {
        type Three = First<N3, N1, N0>;
        type N4 = Times<4>;
        same! {
            <Of<N1, Three, N0> as PerElement<UnitB>>::Least = Of<N0, N0, N1>,
            <Of<N1, Three, N0> as PerElement<UnitB>>::Previous = Of<N0, N0, N4, N4>,
            <Of<N1, Three, N0> as PerElement<UnitB>>::Greatest = Of<N0, N0, N4>,
            <Of<N1, N1, N0> as PerElement<Each<A, N0, Each<B, Three>>>>::Previous =
                Of<N0, N2, Three, N1>,
            <Of<N1, N1, N0> as PerElement<Each<A, N0, Each<B, Three>>>>::Greatest =
                Of<N0, N3, Three>,
        }
    }
}
