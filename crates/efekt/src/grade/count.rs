//! Arithmetic with numbers that are types.

use super::{Times, WithoutLimit};

/// A number without leading zeros, or no limit.
///
/// The arithmetic in this module relies on that. It would take `Times<0, Times<0>>` for less than 9,
/// but not for 0.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a number of occurrences",
    note = "`Times` takes a digit from 0 to 9, and then the number of tens unless it is 0"
)]
pub trait Number {}

impl Number for WithoutLimit {}

impl Number for Times<0> {}

impl<const DIGIT: u8, T> Number for Times<0, Times<DIGIT, T>> where Times<DIGIT, T>: Tens {}

/// A number of tens, which are left out if there are none.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a number of tens",
    note = "`Times` takes a digit from 0 to 9, and then the number of tens unless it is 0"
)]
pub trait Tens {}

impl Tens for () {}

impl<const DIGIT: u8, T> Tens for Times<0, Times<DIGIT, T>> where Times<DIGIT, T>: Tens {}

/// The number after this one.
pub trait Increment {
    type Output;
}

impl Increment for () {
    type Output = Times<1>;
}

impl<T: Increment> Increment for Times<9, T> {
    type Output = Times<0, T::Output>;
}

impl Increment for WithoutLimit {
    type Output = Self;
}

/// The sum of two numbers.
pub trait Add<N> {
    type Output;
}

/// See [`Add`].
pub type Sum<M, N> = <M as Add<N>>::Output;

impl<N> Add<N> for () {
    type Output = N;
}

impl<T> Add<()> for Times<0, T> {
    type Output = Self;
}

impl<const DIGIT: u8, T: Add<U>, U> Add<Times<DIGIT, U>> for Times<0, T> {
    type Output = Times<DIGIT, T::Output>;
}

impl<T> Add<WithoutLimit> for Times<0, T> {
    type Output = WithoutLimit;
}

impl<N> Add<N> for WithoutLimit {
    type Output = Self;
}

/// The product of two numbers.
///
/// `100 * 7` takes as long as `7 * 7`, because this multiplies one digit after the other.
pub trait Multiply<N> {
    type Output;
}

/// See [`Multiply`].
pub type Product<M, N> = <M as Multiply<N>>::Output;

impl<N> Multiply<N> for () {
    type Output = Times<0>;
}

impl<T: Multiply<N>, N> Multiply<N> for Times<0, T>
where
    T::Output: Shift,
{
    type Output = <T::Output as Shift>::Output;
}

impl<N: Repeat> Multiply<N> for WithoutLimit {
    type Output = N::Output;
}

/// This number ten times.
pub trait Shift {
    type Output;
}

impl Shift for Times<0> {
    type Output = Self;
}

impl<const DIGIT: u8, T> Shift for Times<0, Times<DIGIT, T>> {
    type Output = Times<0, Self>;
}

impl Shift for WithoutLimit {
    type Output = Self;
}

/// A digit from 1 to 9 that a number can be multiplied with.
pub trait Several<N> {
    type Output;
}

impl<N> Several<N> for Digit<1> {
    type Output = N;
}

/// The sum of any number of repetitions.
pub trait Repeat {
    type Output;
}

impl Repeat for Times<0> {
    type Output = Self;
}

impl<const DIGIT: u8, T> Repeat for Times<0, Times<DIGIT, T>> {
    type Output = WithoutLimit;
}

impl Repeat for WithoutLimit {
    type Output = Self;
}

pub struct Less;
pub struct Equal;
pub struct Greater;

/// How a number compares with another one.
pub trait Compare<N> {
    type Output;
}

pub type Ordering<M, N> = <M as Compare<N>>::Output;

impl Compare<()> for () {
    type Output = Equal;
}

impl<const DIGIT: u8, T> Compare<Times<DIGIT, T>> for () {
    type Output = Less;
}

impl<const DIGIT: u8, T> Compare<()> for Times<DIGIT, T> {
    type Output = Greater;
}

impl<const DIGIT: u8, T, const OTHER: u8, U> Compare<Times<OTHER, U>> for Times<DIGIT, T>
where
    T: Compare<U>,
    T::Output: OrElse<Digit<DIGIT>, Digit<OTHER>>,
{
    type Output = <T::Output as OrElse<Digit<DIGIT>, Digit<OTHER>>>::Output;
}

impl<const DIGIT: u8, T> Compare<WithoutLimit> for Times<DIGIT, T> {
    type Output = Less;
}

impl<const DIGIT: u8, T> Compare<Times<DIGIT, T>> for WithoutLimit {
    type Output = Greater;
}

impl Compare<WithoutLimit> for WithoutLimit {
    type Output = Equal;
}

/// Lists of numbers are compared like words in a dictionary.
impl<M, T, N, U> Compare<(N, U)> for (M, T)
where
    M: Compare<N>,
    M::Output: OrElse<T, U>,
{
    type Output = <M::Output as OrElse<T, U>>::Output;
}

impl<N, U> Compare<(N, U)> for () {
    type Output = Less;
}

impl<M, T> Compare<()> for (M, T) {
    type Output = Greater;
}

/// This ordering, or that of `M` and `N` if it is [`Equal`].
pub trait OrElse<M, N> {
    type Output;
}

impl<M, N> OrElse<M, N> for Less {
    type Output = Self;
}

impl<M: Compare<N>, N> OrElse<M, N> for Equal {
    type Output = M::Output;
}

impl<M, N> OrElse<M, N> for Greater {
    type Output = Self;
}

/// This number without another one, which must not be greater.
pub trait Subtract<N> {
    type Output;
}

impl<const DIGIT: u8, T, N> Subtract<N> for Times<DIGIT, T>
where
    Self: Deduct<N>,
    <Self as Deduct<N>>::Output: Whole,
{
    type Output = <<Self as Deduct<N>>::Output as Whole>::Output;
}

/// The same for a number of tens, which is left out if it is 0.
pub trait Deduct<N> {
    type Output;
}

impl Deduct<()> for () {
    type Output = Self;
}

impl<const DIGIT: u8, T> Deduct<()> for Times<DIGIT, T> {
    type Output = Self;
}

impl<T: Deduct<U>, U> Deduct<Times<0, U>> for Times<0, T>
where
    T::Output: Untrimmed,
{
    type Output = <T::Output as Untrimmed>::Output;
}

/// The number before this one, which is left out if it is 0. This one is not 0.
pub trait Decrement {
    type Output;
}

impl<T: Decrement> Decrement for Times<0, T> {
    type Output = Times<9, T::Output>;
}

impl Decrement for Times<1> {
    type Output = ();
}

impl<const DIGIT: u8, T> Decrement for Times<1, Times<DIGIT, T>> {
    type Output = Times<0, Times<DIGIT, T>>;
}

/// A number that is 0 if it has been left out.
pub trait Whole {
    type Output;
}

impl Whole for () {
    type Output = Times<0>;
}

impl<const DIGIT: u8, T> Whole for Times<DIGIT, T> {
    type Output = Self;
}

pub struct Digit<const DIGIT: u8>;

/// The digit before this one. There is none for 0.
pub trait Previous {
    type Output;
}

impl Compare<Digit<0>> for Digit<0> {
    type Output = Equal;
}

impl<const DIGIT: u8> Compare<Digit<DIGIT>> for Digit<0>
where
    Digit<DIGIT>: Previous,
{
    type Output = Less;
}

impl<const DIGIT: u8> Compare<Digit<0>> for Digit<DIGIT>
where
    Self: Previous,
{
    type Output = Greater;
}

impl<const DIGIT: u8, const OTHER: u8> Compare<Digit<OTHER>> for Digit<DIGIT>
where
    Self: Previous,
    Digit<OTHER>: Previous,
    <Self as Previous>::Output: Compare<<Digit<OTHER> as Previous>::Output>,
{
    type Output = Ordering<<Self as Previous>::Output, <Digit<OTHER> as Previous>::Output>;
}

/// The lesser and the greater of two numbers that compare like this.
pub trait Select<M, N> {
    type Min;
    type Max;
}

impl<M, N> Select<M, N> for Less {
    type Min = M;
    type Max = N;
}

impl<M, N> Select<M, N> for Equal {
    type Min = M;
    type Max = N;
}

impl<M, N> Select<M, N> for Greater {
    type Min = N;
    type Max = M;
}

pub type Min<M, N> = <Ordering<M, N> as Select<M, N>>::Min;
pub type Max<M, N> = <Ordering<M, N> as Select<M, N>>::Max;

macro_rules! digits {
    ($($previous:literal => $digit:literal),* $(,)?) => {
        $(
            impl<T: Tens> Number for Times<$digit, T> {}

            impl<T: Tens> Tens for Times<$digit, T> {}

            impl<T> Increment for Times<$previous, T> {
                type Output = Times<$digit, T>;
            }

            impl<T, N> Add<N> for Times<$digit, T>
            where
                Times<$previous, T>: Add<N>,
                Sum<Times<$previous, T>, N>: Increment,
            {
                type Output = <Sum<Times<$previous, T>, N> as Increment>::Output;
            }

            impl<T: Multiply<N>, N> Multiply<N> for Times<$digit, T>
            where
                T::Output: Shift,
                Digit<$digit>: Several<N>,
                <T::Output as Shift>::Output: Add<<Digit<$digit> as Several<N>>::Output>,
            {
                type Output =
                    Sum<<T::Output as Shift>::Output, <Digit<$digit> as Several<N>>::Output>;
            }

            impl<T> Repeat for Times<$digit, T> {
                type Output = WithoutLimit;
            }

            impl<T> Shift for Times<$digit, T> {
                type Output = Times<0, Self>;
            }

            impl<T: Trim> Trim for Times<$digit, T> {
                type Output = Times<$digit, T::Output>;
            }

            impl Previous for Digit<$digit> {
                type Output = Digit<$previous>;
            }

            impl<T: Deduct<U>, U> Deduct<Times<0, U>> for Times<$digit, T> {
                type Output = Times<$digit, T::Output>;
            }

            impl<const DIGIT: u8, T, U> Deduct<Times<$digit, U>> for Times<DIGIT, T>
            where
                Self: Deduct<Times<$previous, U>>,
                <Self as Deduct<Times<$previous, U>>>::Output: Decrement,
            {
                type Output = <<Self as Deduct<Times<$previous, U>>>::Output as Decrement>::Output;
            }
        )*
    };
}

macro_rules! decrements {
    ($($previous:literal => $digit:literal),* $(,)?) => {
        $(
            impl<T> Decrement for Times<$digit, T> {
                type Output = Times<$previous, T>;
            }
        )*
    };
}

decrements! {
    1 => 2,
    2 => 3,
    3 => 4,
    4 => 5,
    5 => 6,
    6 => 7,
    7 => 8,
    8 => 9,
}

digits! {
    0 => 1,
    1 => 2,
    2 => 3,
    3 => 4,
    4 => 5,
    5 => 6,
    6 => 7,
    7 => 8,
    8 => 9,
}

macro_rules! several {
    ($($digit:literal = $left:literal + $right:literal),* $(,)?) => {
        $(
            impl<N> Several<N> for Digit<$digit>
            where
                Digit<$left>: Several<N>,
                Digit<$right>: Several<N>,
                <Digit<$left> as Several<N>>::Output: Add<<Digit<$right> as Several<N>>::Output>,
            {
                type Output = Sum<
                    <Digit<$left> as Several<N>>::Output,
                    <Digit<$right> as Several<N>>::Output,
                >;
            }
        )*
    };
}

several! {
    2 = 1 + 1,
    3 = 2 + 1,
    4 = 2 + 2,
    5 = 4 + 1,
    6 = 3 + 3,
    7 = 6 + 1,
    8 = 4 + 4,
    9 = 8 + 1,
}

/// A list of digits, possibly with leading zeros.
pub trait Trim {
    type Output;
}

impl Trim for () {
    type Output = Self;
}

impl<T: Trim> Trim for Times<0, T>
where
    T::Output: Untrimmed,
{
    type Output = <T::Output as Untrimmed>::Output;
}

/// The number of tens after a digit 0, which is left out if it is 0 as well.
pub trait Untrimmed {
    type Output;
}

impl Untrimmed for () {
    type Output = Self;
}

impl<const DIGIT: u8, T> Untrimmed for Times<DIGIT, T> {
    type Output = Times<0, Self>;
}

#[cfg(test)]
mod tests {
    use core::marker::PhantomData;

    use super::*;

    type N9 = Times<9>;
    type N10 = Times<0, Times<1>>;
    type N12 = Times<2, Times<1>>;
    type N99 = Times<9, Times<9>>;
    type N100 = Times<0, Times<0, Times<1>>>;
    type N198 = Times<8, Times<9, Times<1>>>;

    /// Compiles only if both types are the same.
    fn same<T>(_: PhantomData<T>, _: PhantomData<T>) {}

    macro_rules! same {
        ($($left:ty = $right:ty),* $(,)?) => {
            $(same(PhantomData::<$left>, PhantomData::<$right>);)*
        };
    }

    #[test]
    fn a_number_is_subtracted_with_a_borrow() {
        same! {
            <N12 as Subtract<N12>>::Output = Times<0>,
            <N12 as Subtract<N10>>::Output = Times<2>,
            <N12 as Subtract<N9>>::Output = Times<3>,
            <N12 as Subtract<Times<0>>>::Output = N12,
            <N100 as Subtract<Times<1>>>::Output = N99,
            <N100 as Subtract<N99>>::Output = Times<1>,
            <N198 as Subtract<N99>>::Output = N99,
            <N198 as Subtract<N100>>::Output = Times<8, Times<9>>,
            <Times<0> as Subtract<Times<0>>>::Output = Times<0>,
        }
    }

    #[test]
    fn numbers_are_added_with_a_carry() {
        same! {
            Sum<Times<0>, Times<0>> = Times<0>,
            Sum<Times<0>, Times<7>> = Times<7>,
            Sum<Times<7>, Times<0>> = Times<7>,
            Sum<Times<2>, Times<3>> = Times<5>,
            Sum<Times<7>, Times<5>> = N12,
            Sum<N9, Times<1>> = N10,
            Sum<Times<1>, N9> = N10,
            Sum<N10, Times<2>> = N12,
            Sum<Times<2>, N10> = N12,
            Sum<N99, Times<1>> = N100,
            Sum<Times<1>, N99> = N100,
            Sum<N99, N99> = N198,
        }
    }

    #[test]
    fn a_sum_with_unbounded_is_unbounded() {
        same! {
            Sum<WithoutLimit, Times<0>> = WithoutLimit,
            Sum<Times<0>, WithoutLimit> = WithoutLimit,
            Sum<N99, WithoutLimit> = WithoutLimit,
            Sum<WithoutLimit, WithoutLimit> = WithoutLimit,
        }
    }

    #[test]
    fn numbers_are_multiplied_with_a_carry() {
        same! {
            Product<Times<0>, N12> = Times<0>,
            Product<N12, Times<0>> = Times<0>,
            Product<N100, Times<0>> = Times<0>,
            Product<Times<1>, N12> = N12,
            Product<N12, Times<1>> = N12,
            Product<Times<3>, Times<4>> = N12,
            Product<Times<4>, Times<3>> = N12,
            Product<N10, N10> = N100,
            Product<Times<2>, N99> = N198,
            Product<N99, Times<2>> = N198,
            Product<N99, N99> = Times<1, Times<0, Times<8, Times<9>>>>,
            Product<Times<0>, WithoutLimit> = Times<0>,
            Product<Times<1>, WithoutLimit> = WithoutLimit,
            Product<N100, WithoutLimit> = WithoutLimit,
        }
    }

    #[test]
    fn leading_zeros_are_removed() {
        same! {
            <() as Trim>::Output = (),
            <Times<0> as Trim>::Output = (),
            <Times<0, Times<0>> as Trim>::Output = (),
            <Times<2, Times<1, Times<0, Times<0>>>> as Trim>::Output = N12,
            <Times<0, Times<0, Times<1>>> as Trim>::Output = N100,
        }
    }

    #[test]
    fn only_nothing_repeats_to_nothing() {
        same! {
            <Times<0> as Repeat>::Output = Times<0>,
            <Times<1> as Repeat>::Output = WithoutLimit,
            <N10 as Repeat>::Output = WithoutLimit,
            <N100 as Repeat>::Output = WithoutLimit,
            <WithoutLimit as Repeat>::Output = WithoutLimit,
        }
    }

    #[test]
    fn numbers_are_ordered() {
        same! {
            Ordering<Times<0>, Times<0>> = Equal,
            Ordering<Times<0>, Times<1>> = Less,
            Ordering<Times<3>, Times<0>> = Greater,
            Ordering<Times<3>, Times<8>> = Less,
            Ordering<Times<8>, Times<3>> = Greater,
            Ordering<N9, N10> = Less,
            Ordering<N10, N9> = Greater,
            Ordering<N12, N12> = Equal,
            Ordering<N12, N10> = Greater,
            Ordering<N99, N100> = Less,
            Ordering<N198, N99> = Greater,
            Ordering<N198, WithoutLimit> = Less,
            Ordering<WithoutLimit, N198> = Greater,
            Ordering<WithoutLimit, WithoutLimit> = Equal,
        }
    }

    #[test]
    fn a_range_covers_both_numbers() {
        same! {
            Min<N9, N10> = N9,
            Min<N10, N9> = N9,
            Max<N9, N10> = N10,
            Max<N10, N9> = N10,
            Min<N12, N12> = N12,
            Max<N12, N12> = N12,
            Min<WithoutLimit, N12> = N12,
            Max<N12, WithoutLimit> = WithoutLimit,
        }
    }
}
