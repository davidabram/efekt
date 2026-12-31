//! What differs between an effect that succeeds and one that fails.

use super::count::{Compare, Equal, Less, Ordering};
use super::flow::{
    Allows, CanEnd, Charge, Either, Failed, Once, Respects, Skippable, Slot, State, Succeeded,
    Tally, Unreachable, WithinBudget,
};
use super::{AndThen, Bound, Different, Occurs, Optional, OrElse, Same, Then};

/// The states after an operation, if it succeeds and if it fails.
#[must_use]
pub fn outcomes<S, G, I>(state: &State<S>, _: &Slot<G>) -> <State<S> as Split<G, I>>::Output
where
    State<S>: Split<G, I>,
{
    state.split()
}

/// Like [`outcomes`], and requires that the labels of the operation have not occurred more often than the
/// contract allows, whatever the outcome is.
///
/// This is faster to check than separate calls, because the compiler has to find the labels only once.
#[must_use]
pub fn attempt<S, G, I>(state: &State<S>, _: &Slot<G>) -> <State<S> as Split<G, I>>::Output
where
    State<S>: Split<G, I>,
    <State<S> as Split<G, I>>::Output: BothAllow<G, I>,
{
    state.split()
}

/// Requires that the counts are those that the contract promises for a success.
pub fn can_succeed<S: CanSucceed>(_: &State<S>) {}

/// Requires that the counts are those that the contract promises for an error.
pub fn can_fail<S: CanFail>(_: &State<S>) {}

/// A state that an operation with the grade `G` can follow, with a state for each of its outcomes.
///
/// The compiler infers `I`, which lists where the labels of the operation are in the contract.
pub trait Split<G, I> {
    /// A pair of states. A single type is faster to infer than one for each outcome.
    type Output;

    fn split(&self) -> Self::Output;
}

impl<G> Split<G, ()> for State<Unreachable> {
    type Output = (Self, Self);

    fn split(&self) -> Self::Output {
        (Self::NEW, Self::NEW)
    }
}

impl<G, I> Split<G, I> for State<()>
where
    G: Divide<(), I>,
    G::Output: Pair,
{
    type Output = <G::Output as Pair>::States;

    fn split(&self) -> Self::Output {
        G::Output::NEW
    }
}

impl<G, I, H, T> Split<G, I> for State<(H, T)>
where
    G: Divide<(H, T), I>,
    G::Output: Pair,
{
    type Output = <G::Output as Pair>::States;

    fn split(&self) -> Self::Output {
        G::Output::NEW
    }
}

/// What the states of a success and an error are about.
pub trait Pair {
    type States;

    const NEW: Self::States;
}

impl<Success, Failure> Pair for (Success, Failure) {
    type States = (State<Success>, State<Failure>);

    const NEW: Self::States = (State::NEW, State::NEW);
}

/// A grade that can be added to the state `S`, with a state for each outcome.
///
/// The implementations pass types on as associated types. Parameters that the compiler infers would
/// lead to further messages if an operation has no grade or an effect is not declared.
#[diagnostic::on_unimplemented(
    message = "cannot establish the effect count: ungraded operation inside a graded function",
    label = "nothing is known about the effects of this operation",
    note = "an effect has a grade if its function has `#[effects(...)]`, or if its signature states \
            a `Grade`",
    note = "a service method has a grade if the declaration of the service has `#[emits(...)]`",
    note = "`efekt::untracked(future)` states that a future performs no tracked effects"
)]
pub trait Divide<S, I> {
    /// The state after a success, and the one after an error.
    type Output;
}

impl<S> Divide<S, ()> for () {
    type Output = (S, S);
}

impl<S, I, L, B, G> Divide<S, I> for (Occurs<L, B>, G)
where
    L: ?Sized,
    Self: Dependent,
    <Self as Dependent>::Outcomes: Attempt<Self, S, I>,
{
    type Output = <<Self as Dependent>::Outcomes as Attempt<Self, S, I>>::Output;
}

/// How the grade `G` is added to the state `S` for each outcome.
///
/// If its bounds do not depend on the outcome, both states are the same, and the compiler computes only
/// one.
pub trait Attempt<G, S, I> {
    /// The state after a success, and the one after an error.
    type Output;
}

impl<G: Charge<S, Once, I>, S, I> Attempt<G, S, I> for Same {
    type Output = (G::Output, G::Output);
}

impl<G, S, I> Attempt<G, S, I> for Different
where
    G: Charge<S, Succeeded, I> + Charge<S, Failed, I>,
{
    type Output = (
        <G as Charge<S, Succeeded, I>>::Output,
        <G as Charge<S, Failed, I>>::Output,
    );
}

/// A pair of states whose contract allows what the operation with the grade `G` has added to them.
pub trait BothAllow<G, I> {}

impl<G, I, Success, Failure> BothAllow<G, I> for (State<Success>, State<Failure>)
where
    Success: Allows<G, I>,
    Failure: Allows<G, I>,
{
}

impl<S, I, G, H> Divide<S, I> for Then<G, H>
where
    Same: Attempt<Self, S, I>,
{
    type Output = <Same as Attempt<Self, S, I>>::Output;
}

impl<S, I, G> Divide<S, I> for Optional<G>
where
    Same: Attempt<Self, S, I>,
{
    type Output = <Same as Attempt<Self, S, I>>::Output;
}

impl<S, I, J, G, H> Divide<S, (I, J)> for AndThen<G, H>
where
    G: Divide<S, I>,
    G::Output: Continue<Succeeded, H, J>,
{
    type Output = <G::Output as Continue<Succeeded, H, J>>::Output;
}

impl<S, I, J, G, H> Divide<S, (I, J)> for OrElse<G, H>
where
    G: Divide<S, I>,
    G::Output: Continue<Failed, H, J>,
{
    type Output = <G::Output as Continue<Failed, H, J>>::Output;
}

/// The states after two operations, of which the second one follows only if the outcome of the first
/// one is `M`.
pub trait Continue<M, H, J> {
    type Output;
}

impl<H, J, First, Skipped> Continue<Succeeded, H, J> for (First, Skipped)
where
    H: Divide<First, J>,
    H::Output: Join<Succeeded, Skipped>,
{
    type Output = <H::Output as Join<Succeeded, Skipped>>::Output;
}

impl<H, J, First, Skipped> Continue<Failed, H, J> for (Skipped, First)
where
    H: Divide<First, J>,
    H::Output: Join<Failed, Skipped>,
{
    type Output = <H::Output as Join<Failed, Skipped>>::Output;
}

/// Adds the state in which a second operation is skipped, because the outcome of the first one is not
/// `M`, to the states after the second one.
pub trait Join<M, Skipped> {
    type Output;
}

impl<Success, Failure, Skipped: Either<Failure>> Join<Succeeded, Skipped> for (Success, Failure) {
    type Output = (Success, Skipped::Output);
}

impl<Success, Failure, Skipped: Either<Success>> Join<Failed, Skipped> for (Success, Failure) {
    type Output = (Skipped::Output, Failure);
}

/// The part of the outcomes that remains if an operation is executed in a certain way. `States` is a
/// pair of them.
pub trait Combine<S, States> {
    type Output;
}

impl<S, Success: Either<Failure>, Failure> Combine<S, (Success, Failure)> for Once {
    type Output = Success::Output;
}

impl<S, Success: Either<Failure>, Failure> Combine<S, (Success, Failure)> for Skippable
where
    Success::Output: Either<S>,
{
    type Output = <Success::Output as Either<S>>::Output;
}

impl<S, Success, Failure> Combine<S, (Success, Failure)> for Succeeded {
    type Output = Success;
}

impl<S, Success, Failure> Combine<S, (Success, Failure)> for Failed {
    type Output = Failure;
}

impl<S, M, I, G, H> Charge<S, M, I> for AndThen<G, H>
where
    Self: Divide<S, I>,
    M: Combine<S, <Self as Divide<S, I>>::Output>,
{
    type Output = M::Output;
}

impl<S, M, I, G, H> Charge<S, M, I> for OrElse<G, H>
where
    Self: Divide<S, I>,
    M: Combine<S, <Self as Divide<S, I>>::Output>,
{
    type Output = M::Output;
}

impl<S, I, J, G: Respects<S, I>, H: Respects<S, J>> Respects<S, (I, J)> for AndThen<G, H> {}

impl<S, I, J, G: Respects<S, I>, H: Respects<S, J>> Respects<S, (I, J)> for OrElse<G, H> {}

/// Tells whether the bounds of a grade depend on the outcome.
pub trait Dependent {
    type Outcomes: Judge;
}

impl Dependent for () {
    type Outcomes = Same;
}

impl<L: ?Sized, B: Bound, G: Dependent> Dependent for (Occurs<L, B>, G) {
    type Outcomes = <B::Outcomes as Judge>::With<G::Outcomes>;
}

impl<G, H> Dependent for Then<G, H> {
    type Outcomes = Same;
}

impl<G> Dependent for Optional<G> {
    type Outcomes = Same;
}

impl<G, H> Dependent for AndThen<G, H> {
    type Outcomes = Different;
}

impl<G, H> Dependent for OrElse<G, H> {
    type Outcomes = Different;
}

/// Whether the bounds of a grade depend on the outcome.
pub trait Judge {
    /// The same for a grade that also has other bounds.
    type With<Others: Judge>: Judge;
}

impl Judge for Same {
    type With<Others: Judge> = Others;
}

impl Judge for Different {
    type With<Others: Judge> = Self;
}

/// Whether the states after both outcomes fulfill a contract. `States` is a pair of them.
///
/// If the contract makes no difference between the outcomes, the messages do not mention them.
pub trait Accepts<States> {}

impl<Success: Either<Failure>, Failure> Accepts<(Success, Failure)> for Same where
    Success::Output: WithinBudget + CanEnd
{
}

impl<Success: CanSucceed, Failure: CanFail> Accepts<(Success, Failure)> for Different {}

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
