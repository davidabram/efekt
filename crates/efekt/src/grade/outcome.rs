//! What differs between an effect that succeeds and one that fails.

use super::count::{Compare, Equal, Less, Ordering};
use super::flow::{
    CanEnd, Charge, Either, Failed, Once, Respects, Skippable, Slot, State, Succeeded, Tally,
    Unreachable, WithinBudget,
};
use super::{AndThen, Bound, Different, Occurs, Optional, OrElse, Same, Then};

/// The states after an operation that succeeds and after one that fails.
type Outcomes<S, G, I> = (
    <State<S> as Split<G, I>>::Success,
    <State<S> as Split<G, I>>::Failure,
);

/// The states after an operation, if it succeeds and if it fails.
#[must_use]
pub fn outcomes<S, G, I>(state: &State<S>, _: &Slot<G>) -> Outcomes<S, G, I>
where
    State<S>: Split<G, I>,
{
    state.split()
}

/// The state after an operation that succeeds.
#[must_use]
pub fn succeeded<S, G, I>(state: &State<S>, _: &Slot<G>) -> <State<S> as Split<G, I>>::Success
where
    State<S>: Split<G, I>,
{
    state.split().0
}

/// Requires that the counts are those that the contract promises for a success.
pub fn can_succeed<S: CanSucceed>(_: &State<S>) {}

/// Requires that the counts are those that the contract promises for an error.
pub fn can_fail<S: CanFail>(_: &State<S>) {}

/// A state that an operation with the grade `G` can follow, with a state for each of its outcomes.
///
/// The compiler infers `I`, which lists where the labels of the operation are in the contract.
pub trait Split<G, I> {
    type Success;
    type Failure;

    fn split(&self) -> (Self::Success, Self::Failure);
}

impl<G> Split<G, ()> for State<Unreachable> {
    type Success = Self;
    type Failure = Self;

    fn split(&self) -> (Self, Self) {
        (Self::NEW, Self::NEW)
    }
}

impl<G, I, Success, Failure> Split<G, I> for State<()>
where
    G: Divide<(), I, Success = Success, Failure = Failure>,
{
    type Success = State<Success>;
    type Failure = State<Failure>;

    fn split(&self) -> (Self::Success, Self::Failure) {
        (State::NEW, State::NEW)
    }
}

impl<G, I, H, T, Success, Failure> Split<G, I> for State<(H, T)>
where
    G: Divide<(H, T), I, Success = Success, Failure = Failure>,
{
    type Success = State<Success>;
    type Failure = State<Failure>;

    fn split(&self) -> (Self::Success, Self::Failure) {
        (State::NEW, State::NEW)
    }
}

/// A grade that can be added to the state `S`, with a state for each outcome.
#[diagnostic::on_unimplemented(
    message = "cannot establish the effect count: ungraded operation inside a graded function",
    label = "nothing is known about the effects of this operation",
    note = "an effect has a grade if its function has `#[effects(...)]`, or if its signature states \
            a `Grade`",
    note = "a service method has a grade if the declaration of the service has `#[emits(...)]`",
    note = "`efekt::untracked(future)` states that a future performs no tracked effects"
)]
pub trait Divide<S, I> {
    type Success;
    type Failure;
}

impl<S> Divide<S, ()> for () {
    type Success = S;
    type Failure = S;
}

impl<S, I, L, B, G> Divide<S, I> for (Occurs<L, B>, G)
where
    L: ?Sized,
    Self: Charge<S, Succeeded, I> + Charge<S, Failed, I>,
{
    type Success = <Self as Charge<S, Succeeded, I>>::Output;
    type Failure = <Self as Charge<S, Failed, I>>::Output;
}

impl<S, I, G, H> Divide<S, I> for Then<G, H>
where
    Self: Charge<S, Once, I>,
{
    type Success = <Self as Charge<S, Once, I>>::Output;
    type Failure = <Self as Charge<S, Once, I>>::Output;
}

impl<S, I, G> Divide<S, I> for Optional<G>
where
    Self: Charge<S, Once, I>,
{
    type Success = <Self as Charge<S, Once, I>>::Output;
    type Failure = <Self as Charge<S, Once, I>>::Output;
}

impl<S, I, J, G, H> Divide<S, (I, J)> for AndThen<G, H>
where
    G: Divide<S, I>,
    H: Divide<G::Success, J>,
    G::Failure: Either<H::Failure>,
{
    type Success = H::Success;
    type Failure = <G::Failure as Either<H::Failure>>::Output;
}

impl<S, I, J, G, H> Divide<S, (I, J)> for OrElse<G, H>
where
    G: Divide<S, I>,
    H: Divide<G::Failure, J>,
    G::Success: Either<H::Success>,
{
    type Success = <G::Success as Either<H::Success>>::Output;
    type Failure = H::Failure;
}

/// The part of the outcomes that remains if an operation is executed in a certain way.
pub trait Combine<S, Success, Failure> {
    type Output;
}

impl<S, Success: Either<Failure>, Failure> Combine<S, Success, Failure> for Once {
    type Output = Success::Output;
}

impl<S, Success: Either<Failure>, Failure> Combine<S, Success, Failure> for Skippable
where
    Success::Output: Either<S>,
{
    type Output = <Success::Output as Either<S>>::Output;
}

impl<S, Success, Failure> Combine<S, Success, Failure> for Succeeded {
    type Output = Success;
}

impl<S, Success, Failure> Combine<S, Success, Failure> for Failed {
    type Output = Failure;
}

impl<S, M, I, G, H> Charge<S, M, I> for AndThen<G, H>
where
    Self: Divide<S, I>,
    M: Combine<S, <Self as Divide<S, I>>::Success, <Self as Divide<S, I>>::Failure>,
{
    type Output = M::Output;
}

impl<S, M, I, G, H> Charge<S, M, I> for OrElse<G, H>
where
    Self: Divide<S, I>,
    M: Combine<S, <Self as Divide<S, I>>::Success, <Self as Divide<S, I>>::Failure>,
{
    type Output = M::Output;
}

impl<S, I, J, G: Respects<S, I>, H: Respects<S, J>> Respects<S, (I, J)> for AndThen<G, H> {}

impl<S, I, J, G: Respects<S, I>, H: Respects<S, J>> Respects<S, (I, J)> for OrElse<G, H> {}

/// Whether the bounds of a contract depend on the outcome.
pub trait Judge {
    /// The same for a contract that also has other bounds.
    type With<Others: Judge>: Judge;
}

impl Judge for Same {
    type With<Others: Judge> = Others;
}

impl Judge for Different {
    type With<Others: Judge> = Self;
}

/// Whether the states after both outcomes fulfill a contract.
///
/// If the contract makes no difference between the outcomes, the messages do not mention them.
pub trait Accepts<Success, Failure> {}

impl<Success: Either<Failure>, Failure> Accepts<Success, Failure> for Same where
    Success::Output: WithinBudget + CanEnd
{
}

impl<Success: CanSucceed, Failure: CanFail> Accepts<Success, Failure> for Different {}

/// A state in which the function can return `Ok`.
pub trait CanSucceed {}

impl CanSucceed for Unreachable {}

impl CanSucceed for () {}

impl<L, B, Min, Max, T> CanSucceed for (Tally<L, B, Min, Max>, T)
where
    L: ?Sized,
    B: Bound,
    <B::Success as Bound>::Min: Compare<Min>,
    Ordering<<B::Success as Bound>::Min, Min>: FulfillsSuccess<L, B::Success, Min, Max>,
    Max: Compare<<B::Success as Bound>::Max>,
    Ordering<Max, <B::Success as Bound>::Max>: AllowedOnSuccess<L, B::Success, Max>,
    T: CanSucceed,
{
}

/// A state in which the function can return `Err`.
pub trait CanFail {}

impl CanFail for Unreachable {}

impl CanFail for () {}

impl<L, B, Min, Max, T> CanFail for (Tally<L, B, Min, Max>, T)
where
    L: ?Sized,
    B: Bound,
    <B::Failure as Bound>::Min: Compare<Min>,
    Ordering<<B::Failure as Bound>::Min, Min>: FulfillsFailure<L, B::Failure, Min, Max>,
    Max: Compare<<B::Failure as Bound>::Max>,
    Ordering<Max, <B::Failure as Bound>::Max>: AllowedOnFailure<L, B::Failure, Max>,
    T: CanFail,
{
}

/// How the least number that is declared for a success compares with the actual one.
#[diagnostic::on_unimplemented(
    message = "effect count mismatch on success: `{L}` is declared as `{B}`, but occurs between \
               `{Min}` and `{Max}`",
    label = "the function can return `Ok` here",
    note = "`on_ok(...)` applies wherever the function returns `Ok`, and wherever it is not known \
            whether it does",
    note = "a bound outside of `on_ok(...)` and `on_err(...)` applies to both outcomes"
)]
pub trait FulfillsSuccess<L: ?Sized, B, Min, Max> {}

impl<L: ?Sized, B, Min, Max> FulfillsSuccess<L, B, Min, Max> for Less {}

impl<L: ?Sized, B, Min, Max> FulfillsSuccess<L, B, Min, Max> for Equal {}

/// How the least number that is declared for an error compares with the actual one.
#[diagnostic::on_unimplemented(
    message = "effect count mismatch on error: `{L}` is declared as `{B}`, but occurs between \
               `{Min}` and `{Max}`",
    label = "the function can return `Err` here",
    note = "`on_err(...)` applies wherever the function returns `Err`, including errors that `?` \
            returns early, and wherever it is not known whether it does",
    note = "a bound outside of `on_ok(...)` and `on_err(...)` applies to both outcomes"
)]
pub trait FulfillsFailure<L: ?Sized, B, Min, Max> {}

impl<L: ?Sized, B, Min, Max> FulfillsFailure<L, B, Min, Max> for Less {}

impl<L: ?Sized, B, Min, Max> FulfillsFailure<L, B, Min, Max> for Equal {}

/// How the greatest number of occurrences compares with the one that is declared for a success.
#[diagnostic::on_unimplemented(
    message = "effect budget exceeded on success: `{L}` is declared as `{B}`, but may occur `{Max}`",
    label = "the function can return `Ok` here",
    note = "`on_ok(...)` applies wherever the function returns `Ok`, and wherever it is not known \
            whether it does",
    note = "a bound outside of `on_ok(...)` and `on_err(...)` applies to both outcomes",
    note = "an effect that only `on_err(...)` lists is declared as `Exactly<Times<0>>` on success"
)]
pub trait AllowedOnSuccess<L: ?Sized, B, Max> {}

impl<L: ?Sized, B, Max> AllowedOnSuccess<L, B, Max> for Less {}

impl<L: ?Sized, B, Max> AllowedOnSuccess<L, B, Max> for Equal {}

/// How the greatest number of occurrences compares with the one that is declared for an error.
#[diagnostic::on_unimplemented(
    message = "effect budget exceeded on error: `{L}` is declared as `{B}`, but may occur `{Max}`",
    label = "the function can return `Err` here",
    note = "`on_err(...)` applies wherever the function returns `Err`, including errors that `?` \
            returns early, and wherever it is not known whether it does",
    note = "a bound outside of `on_ok(...)` and `on_err(...)` applies to both outcomes",
    note = "an effect that only `on_ok(...)` lists is declared as `Exactly<Times<0>>` on error"
)]
pub trait AllowedOnFailure<L: ?Sized, B, Max> {}

impl<L: ?Sized, B, Max> AllowedOnFailure<L, B, Max> for Less {}

impl<L: ?Sized, B, Max> AllowedOnFailure<L, B, Max> for Equal {}
