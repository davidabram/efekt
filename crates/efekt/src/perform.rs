use crate::computation::Provide;
use crate::{Computation, Effect};

/// What an effectful function can await.
///
/// `#[effect]` turns `operation.await` into `Perform::perform(operation, env).await`. The type of the
/// operation decides what that means. An effect runs in the environment, and a future is awaited as
/// it is. [`Effect`] is not a future, so nothing can be both.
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
    type Future = Provide<C, R>;

    fn perform(self, env: R) -> Provide<C, R> {
        Provide::new(self.into_computation(), env)
    }
}
