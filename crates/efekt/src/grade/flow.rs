//! Follows the control flow of a graded function and compares it with the contract.
//!
//! `#[effect]` generates calls of these functions in a branch that never runs. The compiler checks their types
//! and discards them. Every value here has a size of zero.
//!
//! The branch begins with [`impossible`], so the borrow checker ignores the rest of it. That saves the time to
//! prove everything again. But only the borrow checker tells lifetimes apart, and a label can have some. So
//! there is one proof in code that it sees: [`DeclaredIn`] says that the labels of an operation are those of the
//! contract at certain positions, and everything else here relies on these positions.

use core::marker::PhantomData;

use super::count::{Add, Compare, Equal, Less, Max, Min, Ordering, Select, Sum};
use super::outcome::{Accepts, Dependent, Divide};
use super::{AndThen, Bound, Depends, Linear, Occurs, Optional, OrElse, Then, Times, WithoutLimit};
use crate::{Effect, Planned};

/// The grade of an operation, which the compiler infers where the operation is awaited.
///
/// `I` lists where its labels are in the contract. A slot is also the contract itself, or the state in which a
/// `break` leaves a block. Then there is no `I`.
///
/// The second field makes the type invariant. So a label keeps its lifetimes on the way from the operation to the
/// contract, even if it could have shorter or longer ones.
pub struct Slot<G, I = ()>(pub PhantomData<fn() -> (G, I)>, PhantomData<fn(G)>);

impl<G, I> Slot<G, I> {
    /// A slot whose grade is inferred.
    pub const NEW: Self = Self(PhantomData, PhantomData);
}

impl<G, I> Clone for Slot<G, I> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<G, I> Copy for Slot<G, I> {}

/// What can have happened when execution reaches a certain point.
///
/// `S` is a list of [`Tally`], or [`Unreachable`].
///
/// The fields of a state and a slot are public, because the location of an expression such as `(state).0` can
/// differ from that of the variable. The compiler reports it if a contract is violated.
pub struct State<S>(pub PhantomData<S>);

impl<S> State<S> {
    pub(super) const NEW: Self = Self(PhantomData);
}

impl<S> Clone for State<S> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<S> Copy for State<S> {}

/// The label `L`, whose bound is `B`, has occurred between `Min` and `Max` times.
pub struct Tally<L: ?Sized, B, Min, Max>(PhantomData<(B, Min, Max)>, PhantomData<L>);

/// The state of code that follows a `return` or a `break`.
pub enum Unreachable {}

/// Every other state. So the compiler knows which positions to infer: [`Nowhere`] for a state that is never
/// reached, and those of the labels for any other.
pub trait Reachable {}

impl Reachable for () {}

impl<H, T> Reachable for (H, T) {}

/// A type without any value.
pub enum Impossible {}

/// Begins code that only the type checker has to see.
///
/// No path through the function leads past this call, so the borrow checker ignores what follows. The type
/// checker does not know that. After a `return` it would, and would then check the types of every function
/// again whenever another one has been edited.
///
/// # Panics
///
/// Always, but nothing ever calls it.
#[must_use]
pub fn impossible() -> Impossible {
    unreachable!("the description of a function never runs")
}

/// The state in which a function with the contract `G` begins.
#[must_use]
pub fn begin<G: Contract>(_: Slot<G>) -> State<G::Start> {
    State::NEW
}

/// The state in which a function with the grade `G` begins in one of several cases.
///
/// Together, the cases contain every length that the slices can have. `C` is the same contract, with the numbers
/// that it has in this case.
#[must_use]
pub fn assume<C: Contract, G: Restated<C>>(_: Slot<G>) -> State<C::Start> {
    State::NEW
}

/// The state after an operation that completes, whether it succeeds or fails.
#[must_use]
pub fn after<S, G, I>(_: PhantomData<S>, _: PhantomData<fn() -> (G, I)>) -> State<G::Output>
where
    G: Charge<S, Once, I>,
{
    State::NEW
}

/// Like [`after`], and requires that the labels of the operation have not occurred more often than the
/// contract allows.
///
/// This is faster to check than separate calls.
#[must_use]
pub fn spend<S, G, I>(_: PhantomData<S>, _: PhantomData<fn() -> (G, I)>) -> State<G::Output>
where
    G: Charge<S, Once, I>,
    G::Output: Allows<G, I>,
{
    State::NEW
}

/// The state after one of two branches.
#[must_use]
pub fn either<S, T>(_: State<S>, _: State<T>) -> State<S::Output>
where
    S: Either<T>,
{
    State::NEW
}

/// The state after two parts that count separately, whichever of them comes first.
#[must_use]
pub fn plus<S, T>(_: State<S>, _: State<T>) -> State<S::Output>
where
    S: Plus<T>,
{
    State::NEW
}

/// The state after an expression that does not complete.
#[must_use]
pub fn unreachable() -> State<Unreachable> {
    State::NEW
}

/// Remembers the state in which a `break` leaves a block.
pub fn leave<S>(_: State<S>, _: Slot<S>) {}

/// The state in which a `break` has left a block.
#[must_use]
pub fn arrive<S>(_: Slot<S>) -> State<S> {
    State::NEW
}

/// Requires that the labels of an operation have not occurred more often than the contract allows.
pub fn within_budget<S: Allows<G, I>, G, I>(_: PhantomData<S>, _: PhantomData<fn() -> (G, I)>) {}

/// Requires that every label has occurred as often as the contract promises.
pub fn can_end<S: CanEnd>(_: PhantomData<S>) {}

/// Creates the variables `V` that refer to the contract `C`.
///
/// The slot for the contract comes from [`graded`](crate::effect::graded), which also tells callers the grade.
/// So `C` has the lifetimes that they see, although the macro writes the contract again for this call. In a
/// body, `'_` would stand for any lifetime.
///
/// The borrow checker sees this call, so the labels of each operation are those of the contract.
#[must_use]
pub fn link<C, V: LinkedTo<C>>(_: Slot<C>) -> V {
    V::NEW
}

/// Turns the grade that callers see into the contract `C`, which has other names for the lengths of slices.
///
/// The borrow checker sees this call, too.
#[must_use]
pub fn restated<C, V: LinkedTo<C>, G: Restated<C>>(_: Slot<G>) -> (Slot<C>, V) {
    (Slot::NEW, V::NEW)
}

/// A grade with the same labels as the contract `C`, in the same order.
///
/// The macro writes both of them for the same function, so only the meaning of a label could differ: a lifetime
/// that is left out, or a name that stands for something else in the body.
#[diagnostic::on_unimplemented(
    message = "a label of this contract has the name of another type in the function",
    label = "the label is hidden in this function",
    note = "the contract depends on the length of a slice such as `ids`, and `ids_len` stands for that length; \
            choose another name for the label"
)]
pub trait Restated<C> {}

impl Restated<()> for () {}

impl<L: ?Sized, A, B, G: Restated<C>, C> Restated<(Occurs<L, B>, C)> for (Occurs<L, A>, G) {}

/// A list of variables. Every slot among them is for an operation that has the labels of the contract `C` at
/// the positions in its type.
///
/// An element can also be a list of several slots for the same operation.
pub trait LinkedTo<C> {
    const NEW: Self;
}

impl<C> LinkedTo<C> for () {
    const NEW: Self = ();
}

impl<C, G: DeclaredIn<C, I>, I, V: LinkedTo<C>> LinkedTo<C> for (Slot<G, I>, V) {
    const NEW: Self = (Slot::NEW, V::NEW);
}

impl<C, G: DeclaredIn<C, I>, I, M: Mention<C, G>, V: LinkedTo<C>> LinkedTo<C>
    for ((Slot<G, I>, M), V)
{
    const NEW: Self = ((Slot::NEW, M::NEW), V::NEW);
}

/// More slots for an operation with the grade `G`.
pub trait Mention<C, G> {
    const NEW: Self;
}

impl<C, G: DeclaredIn<C, I>, I> Mention<C, G> for Slot<G, I> {
    const NEW: Self = Self::NEW;
}

impl<C, G: DeclaredIn<C, I>, I, M: Mention<C, G>> Mention<C, G> for (Slot<G, I>, M) {
    const NEW: Self = (Slot::NEW, M::NEW);
}

/// States that an operation is never performed.
pub fn skipped<G>(_: Slot<G, Nowhere>) {}

/// A grade whose labels are those of the contract `C` at the positions `I`.
///
/// The compiler infers `I` from the state before the operation, which counts the labels of the contract. This
/// proves for a label with lifetimes that they are the same.
pub trait DeclaredIn<C, I> {}

/// An operation that is never performed can have any label.
pub enum Nowhere {}

impl<C, G> DeclaredIn<C, Nowhere> for G {}

impl<C> DeclaredIn<C, ()> for () {}

impl<C: Lists<L, I>, L: ?Sized, B, G: DeclaredIn<C, J>, I, J> DeclaredIn<C, (I, J)>
    for (Occurs<L, B>, G)
{
}

impl<C, G: DeclaredIn<C, I>, I> DeclaredIn<C, (I,)> for Optional<G> {}

macro_rules! sequences {
    ($($grade:ident)*) => {
        $(
            impl<C, G: DeclaredIn<C, I>, H: DeclaredIn<C, J>, I, J> DeclaredIn<C, (I, J)>
                for $grade<G, H>
            {
            }
        )*
    };
}

sequences!(Then AndThen OrElse);

/// A contract that has the label `L` at the position `I`, or does not have it at all.
///
/// Another label is no error yet, because the operation could be one that is never performed. No state counts
/// a label at the position [`Undeclared`], so the check of any other operation fails and names the label.
pub trait Lists<L: ?Sized, I> {}

/// The label is not in the list.
pub enum Undeclared {}

impl<L: ?Sized> Lists<L, Undeclared> for () {}

impl<L: ?Sized, B, T> Lists<L, Here> for (Occurs<L, B>, T) {}

impl<L: ?Sized, H, T: Lists<L, I>, I> Lists<L, There<I>> for (H, T) {}

/// A list of labels and their bounds.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a contract",
    note = "a contract is a list of labels with their bounds, as in `grade!(Read = exactly(1))`"
)]
pub trait Contract: Dependent {
    /// The state in which nothing has occurred.
    type Start;
}

impl Contract for () {
    type Start = ();
}

impl<L: ?Sized, B: Bound, G: Contract> Contract for (Occurs<L, B>, G) {
    type Start = (Tally<L, B, Times<0>, Times<0>>, G::Start);
}

/// A grade that can be added to the state `S`, if its parts are executed like `M`.
///
/// The compiler infers `I`, which lists where the labels of the operation are in the contract.
#[diagnostic::on_unimplemented(
    message = "cannot establish the effect count: ungraded operation inside a graded function",
    label = "nothing is known about the effects of this operation",
    note = "an effect has a grade if its function has `#[effects(...)]`, or if its signature states \
            a `Grade`",
    note = "a service method has a grade if the declaration of the service has `#[emits(...)]`",
    note = "`efekt::untracked(future)` states that a future performs no tracked effects"
)]
pub trait Charge<S, M, I> {
    type Output;
}

impl<G, M> Charge<Unreachable, M, Nowhere> for G {
    type Output = Unreachable;
}

impl<M> Charge<(), M, ()> for () {
    type Output = ();
}

impl<H, T, M> Charge<(H, T), M, ()> for () {
    type Output = (H, T);
}

impl<S, M, I, J, L, B, G> Charge<S, M, (I, J)> for (Occurs<L, B>, G)
where
    L: ?Sized,
    M: Mode<B>,
    S: Record<L, M::Min, M::Max, I>,
    G: Charge<S::Output, M, J>,
{
    type Output = G::Output;
}

impl<S, M, I, J, G, H> Charge<S, M, (I, J)> for Then<G, H>
where
    S: Reachable,
    M: Skip,
    G: Charge<S, M::Part, I>,
    H: Charge<G::Output, M::Part, J>,
{
    type Output = H::Output;
}

impl<S, M, I, G> Charge<S, M, (I,)> for Optional<G>
where
    S: Reachable,
    M: Skip,
    G: Charge<S, M::Output, I>,
{
    type Output = G::Output;
}

/// An operation that is executed once.
pub enum Once {}

/// An operation that is executed once or not at all.
pub enum Skippable {}

/// An operation that is executed once and succeeds.
pub enum Succeeded {}

/// An operation that is executed once and fails.
pub enum Failed {}

/// The range that remains of the bound `B` if an operation is executed in a certain way.
pub trait Mode<B> {
    type Min;
    type Max;
}

impl<B: Bound> Mode<B> for Once {
    type Min = B::Min;
    type Max = B::Max;
}

impl<B: Bound> Mode<B> for Skippable {
    type Min = Times<0>;
    type Max = B::Max;
}

impl<B: Bound> Mode<B> for Succeeded {
    type Min = <B::Success as Bound>::Min;
    type Max = <B::Success as Bound>::Max;
}

impl<B: Bound> Mode<B> for Failed {
    type Min = <B::Failure as Bound>::Min;
    type Max = <B::Failure as Bound>::Max;
}

/// How the parts of an operation are executed.
pub trait Skip {
    /// The mode of a part whose outcome is not that of the operation.
    type Part;

    /// The mode of a part that can be skipped.
    type Output;
}

impl Skip for Once {
    type Part = Self;
    type Output = Skippable;
}

impl Skip for Skippable {
    type Part = Self;
    type Output = Self;
}

impl Skip for Succeeded {
    type Part = Once;
    type Output = Skippable;
}

impl Skip for Failed {
    type Part = Once;
    type Output = Skippable;
}

/// The label is the first one of the list.
pub enum Here {}

/// The label is at the position `I` of the rest of the list.
pub struct There<I>(PhantomData<I>);

/// A state that counts the label `L`.
///
/// The position `I` is what keeps the implementations apart, because Rust cannot express that two
/// types differ. Only one position leads to the label, so the compiler can infer it.
#[diagnostic::on_unimplemented(
    message = "undeclared effect: `{L}` is not part of the contract of this function",
    label = "performs `{L}`",
    note = "a contract forbids every effect that it does not list; add `{L}` to `#[effects(...)]`"
)]
pub trait Record<L: ?Sized, Least, Greatest, I> {
    type Output;
}

impl<L, B, Min, Max, Least, Greatest, T> Record<L, Least, Greatest, Here>
    for (Tally<L, B, Min, Max>, T)
where
    L: ?Sized,
    Min: Add<Least>,
    Max: Add<Greatest>,
{
    type Output = (Tally<L, B, Sum<Min, Least>, Sum<Max, Greatest>>, T);
}

impl<L, H, Least, Greatest, T, I> Record<L, Least, Greatest, There<I>> for (H, T)
where
    L: ?Sized,
    T: Record<L, Least, Greatest, I>,
{
    type Output = (H, T::Output);
}

/// A state that a branch can join.
pub trait Either<S> {
    type Output;
}

impl<S> Either<S> for Unreachable {
    type Output = S;
}

impl Either<Unreachable> for () {
    type Output = Self;
}

impl Either<()> for () {
    type Output = Self;
}

impl<H, T> Either<Unreachable> for (H, T) {
    type Output = Self;
}

impl<L, B, S, T, Min1, Max1, Min2, Max2> Either<(Tally<L, B, Min2, Max2>, T)>
    for (Tally<L, B, Min1, Max1>, S)
where
    L: ?Sized,
    S: Either<T>,
    Min1: Compare<Min2>,
    Max1: Compare<Max2>,
    Ordering<Min1, Min2>: Select<Min1, Min2>,
    Ordering<Max1, Max2>: Select<Max1, Max2>,
{
    type Output = (Tally<L, B, Min<Min1, Min2>, Max<Max1, Max2>>, S::Output);
}

/// A state to which the counts of another one can be added.
pub trait Plus<S> {
    type Output;
}

impl<S> Plus<S> for Unreachable {
    type Output = Self;
}

impl Plus<Unreachable> for () {
    type Output = Unreachable;
}

impl Plus<()> for () {
    type Output = Self;
}

impl<H, T> Plus<Unreachable> for (H, T) {
    type Output = Unreachable;
}

impl<L, B, S, T, Min1, Max1, Min2, Max2> Plus<(Tally<L, B, Min2, Max2>, T)>
    for (Tally<L, B, Min1, Max1>, S)
where
    L: ?Sized,
    S: Plus<T>,
    Min1: Add<Min2>,
    Max1: Add<Max2>,
{
    type Output = (Tally<L, B, Sum<Min1, Min2>, Sum<Max1, Max2>>, S::Output);
}

/// A state in which the labels of the grade `G` have not occurred too often.
///
/// This is not a property of `State<Self>`, because the compiler would then guess the state after an
/// operation that is not allowed, which leads to further messages.
pub trait Allows<G, I> {}

impl<G, I> Allows<G, I> for Unreachable {}

impl<G: Respects<(), I>, I> Allows<G, I> for () {}

impl<G: Respects<(H, T), I>, I, H, T> Allows<G, I> for (H, T) {}

/// A grade whose labels have not occurred too often in the state `S`.
pub trait Respects<S, I> {}

impl<S> Respects<S, ()> for () {}

impl<S, I, J, L, B, G> Respects<S, (I, J)> for (Occurs<L, B>, G)
where
    L: ?Sized,
    S: Find<L, I>,
    S::Max: Within<L, S::Bound>,
    G: Respects<S, J>,
{
}

impl<S, I, J, G: Respects<S, I>, H: Respects<S, J>> Respects<S, (I, J)> for Then<G, H> {}

impl<S, I, G: Respects<S, I>> Respects<S, (I,)> for Optional<G> {}

/// A state that counts the label `L` at the position `I`.
pub trait Find<L: ?Sized, I> {
    type Bound: Bound;
    type Max;
}

impl<L: ?Sized, B: Bound, Min, Max, T> Find<L, Here> for (Tally<L, B, Min, Max>, T) {
    type Bound = B;
    type Max = Max;
}

impl<L: ?Sized, H, T: Find<L, I>, I> Find<L, There<I>> for (H, T) {
    type Bound = T::Bound;
    type Max = T::Max;
}

/// A state in which no label has occurred too often.
pub trait WithinBudget {}

impl WithinBudget for Unreachable {}

impl WithinBudget for () {}

impl<L, B, Min, Max, T> WithinBudget for (Tally<L, B, Min, Max>, T)
where
    L: ?Sized,
    B: Bound,
    Max: Within<L, B>,
    T: WithinBudget,
{
}

/// A greatest number of occurrences that the bound `B` of the label `L` allows.
pub trait Within<L: ?Sized, B> {}

impl<L, B, const DIGIT: u8, T> Within<L, B> for Times<DIGIT, T>
where
    L: ?Sized,
    B: Bound,
    Self: Compare<B::Max>,
    Ordering<Self, B::Max>: AllowedBy<L, B, Self>,
{
}

impl<L, B, C, T, D> Within<L, B> for Linear<C, T, D>
where
    L: ?Sized,
    B: Bound,
    Self: Compare<B::Max>,
    Ordering<Self, B::Max>: AllowedBy<L, B, Self>,
{
}

impl<L: ?Sized, B: Bound> Within<L, B> for WithoutLimit where B::Max: AllowsAny<L, B> {}

/// The greatest number of occurrences of the bound `B`, if there is no limit.
#[diagnostic::on_unimplemented(
    message = "cannot establish a finite effect bound: `{L}` is declared as `{B}`, but may occur \
               any number of times",
    label = "`{L}` has no upper bound here",
    note = "an operation in a loop counts for every iteration; their number is known only for \
            ranges of literals or constants, as in `for id in 0..4`, for `for id in [1, 2]`, for an \
            iterator of the standard library with a literal, as in `ids.iter().take(4)`, and for \
            slices if the contract contains a length, as in `exactly(ids.len())`",
    note = "a length is followed through variables without `mut` and the adapters `enumerate`, `filter`, \
            `filter_map`, `rev`, `skip` and `take`, but not through calculations or other methods",
    note = "a function whose contract contains a length can occur any number of times unless it is called \
            directly with a parameter of this function or a part of one",
    note = "declare `{L}` as `unlimited` or `at_least(N)` if there is no limit"
)]
pub trait AllowsAny<L: ?Sized, B> {}

impl<L: ?Sized, B> AllowsAny<L, B> for WithoutLimit {}

/// How the greatest number of occurrences compares with the declared one.
#[diagnostic::on_unimplemented(
    message = "effect budget exceeded: `{L}` is declared as `{B}`, but may occur `{Max}`",
    label = "exceeds the budget for `{L}`",
    note = "an operation in a loop counts for every iteration"
)]
pub trait AllowedBy<L: ?Sized, B, Max> {}

impl<L: ?Sized, B, Max> AllowedBy<L, B, Max> for Less {}

impl<L: ?Sized, B, Max> AllowedBy<L, B, Max> for Equal {}

/// A state in which every label has occurred often enough.
pub trait CanEnd {}

impl CanEnd for Unreachable {}

impl CanEnd for () {}

impl<L, B, Min, Max, T> CanEnd for (Tally<L, B, Min, Max>, T)
where
    L: ?Sized,
    B: Bound,
    B::Min: Compare<Min>,
    Ordering<B::Min, Min>: Fulfills<L, B, Min, Max>,
    T: CanEnd,
{
}

/// How the declared least number of occurrences compares with the actual one.
#[diagnostic::on_unimplemented(
    message = "effect count mismatch: `{L}` is declared as `{B}`, but occurs between `{Min}` and \
               `{Max}`",
    label = "the function can end here",
    note = "a contract applies wherever a function returns, including errors that `?` returns early"
)]
pub trait Fulfills<L: ?Sized, B, Min, Max> {}

impl<L: ?Sized, B, Min, Max> Fulfills<L, B, Min, Max> for Less {}

impl<L: ?Sized, B, Min, Max> Fulfills<L, B, Min, Max> for Equal {}

/// An effect whose grade fulfills the contract `G`.
///
/// Until the outcome is known, no effect has occurred more often than in the end, so the bounds of
/// both outcomes include the limit for everything before.
///
/// There is no need to implement this trait.
pub trait Satisfies<G, I> {}

impl<C, G, I, D> Satisfies<G, I> for Effect<C>
where
    C: Planned,
    G: Contract,
    C::Grade: Known<Grade = D>,
    D: Divide<G::Start, I>,
    G::Outcomes: Accepts<D::Output>,
{
}

/// A grade that says anything about the effects of an operation.
///
/// Any grade can be added to [`Unreachable`]. While the contract is not known, the compiler would take that for
/// the only way to add an unknown grade, and report that the function is never executed.
#[diagnostic::on_unimplemented(
    message = "cannot establish the effect count: ungraded operation inside a graded function",
    label = "nothing is known about the effects of this operation",
    note = "an effect has a grade if its function has `#[effects(...)]`, or if its signature states \
            a `Grade`",
    note = "a service method has a grade if the declaration of the service has `#[emits(...)]`",
    note = "`efekt::untracked(future)` states that a future performs no tracked effects"
)]
pub trait Known {
    type Grade;
}

impl<L: ?Sized, B, G> Known for (Occurs<L, B>, G) {
    type Grade = Self;
}

macro_rules! known {
    ($([$($parameter:ident)*] $grade:ty),* $(,)?) => {
        $(
            impl<$($parameter),*> Known for $grade {
                type Grade = Self;
            }
        )*
    };
}

known! {
    [] (),
    [G] Optional<G>,
    [G H] Then<G, H>,
    [G H] AndThen<G, H>,
    [G H] OrElse<G, H>,
    [A G] Depends<A, G>,
}

/// Borrows a variable until the end of the scope of this one.
///
/// It is declared in front of a macro, and gets its value in a branch that never runs, but that the borrow
/// checker sees. There, the variable that it borrows has to exist for longer, so it has been declared earlier.
/// A variable that the macro declares has not.
pub struct DeclaredBeforeMacro<'a>(PhantomData<fn(&'a ()) -> &'a ()>);

impl Drop for DeclaredBeforeMacro<'_> {
    fn drop(&mut self) {}
}

/// Requires that a name refers to a variable from before the macro.
///
/// # Panics
///
/// Always, but nothing ever calls it.
#[must_use]
pub fn same_variable<T: ?Sized>(_: &T) -> DeclaredBeforeMacro<'_> {
    never()
}

/// Requires that a name refers to a function, or to a variable from before the macro.
///
/// # Panics
///
/// Always, but nothing ever calls it.
#[must_use]
pub fn same_function<F>(function: &F, _: F) -> DeclaredBeforeMacro<'_> {
    same_variable(function)
}

/// A value for a `return` that never happens.
///
/// # Panics
///
/// Always, but nothing ever calls it.
#[must_use]
pub fn never<T>() -> T {
    unreachable!("the description of a function never runs")
}

/// The result of a macro whose expansion `#[effect]` cannot see.
///
/// A closure that returns this type rejects every `return`, `?` and `.await` that the macro contains.
pub struct Contained<T>(pub T);
