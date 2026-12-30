use crate::computation::Run;
use crate::grade::Ungraded;
use crate::grade::flow::Slot;
use crate::{Computation, Effect, Operation, Planned};

/// What an effectful function can await.
///
/// `#[effect]` turns `operation.await` into `Perform::perform(operation, env).await`. The type of the
/// operation decides what that means. An effect runs in the environment, and a future is awaited as
/// it is. [`Effect`] and [`Operation`] are not futures, so nothing can be both.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is neither an effect nor a future",
    label = "cannot be awaited"
)]
pub trait Perform<R> {
    /// The result of the operation.
    type Output;

    /// The future that performs the operation.
    type Future: Future<Output = Self::Output>;

    /// Starts the operation in an environment.
    fn perform(self, env: R) -> Self::Future;
}

impl<R, F: IntoFuture> Perform<R> for F {
    type Output = F::Output;
    type Future = F::IntoFuture;

    fn perform(self, _: R) -> F::IntoFuture {
        self.into_future()
    }
}

impl<R, C: Computation<R>> Perform<R> for Effect<C> {
    type Output = Result<C::Output, C::Error>;
    type Future = Run<C, R>;

    fn perform(self, env: R) -> Run<C, R> {
        Run::new(self.start(env))
    }
}

impl<R, F: IntoFuture, G> Perform<R> for Operation<F, G> {
    type Output = F::Output;
    type Future = F::IntoFuture;

    fn perform(self, _: R) -> F::IntoFuture {
        self.into_future()
    }
}

/// What a graded function can await, and what is known about it.
///
/// Every future has the grade [`Ungraded`]. That includes the future of an effect that runs by hand,
/// because a future does not tell where it comes from.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is neither an effect nor a future",
    label = "cannot be awaited"
)]
pub trait Graded {
    type Grade;
}

impl<F: IntoFuture> Graded for F {
    type Grade = Ungraded;
}

impl<C: Planned> Graded for Effect<C> {
    type Grade = C::Grade;
}

impl<F: IntoFuture, G> Graded for Operation<F, G> {
    type Grade = G;
}

/// Tells the slot of an operation its grade, and returns the operation.
#[inline(always)]
#[expect(clippy::inline_always, reason = "it only exists for its type")]
pub fn recorded<O: Graded>(operation: O, _: Slot<O::Grade>) -> O {
    operation
}
