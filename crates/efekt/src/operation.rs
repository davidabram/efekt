use core::marker::PhantomData;

/// A call of a service method that has not been performed yet.
///
/// In a function with [`#[effects]`](macro@crate::effect#effects), the methods of services return
/// this type. It carries the grade `G` that `#[emits]` declares, and it is not a future. Only the
/// `.await` of such a function performs it, which is also where it counts.
///
/// It can be stored, passed on and returned like any other value. Dropping it performs nothing.
#[must_use = "operations do nothing until they are awaited"]
pub struct Operation<F: IntoFuture, G> {
    future: F,
    /// This makes the type invariant, so the labels keep their lifetimes.
    grade: PhantomData<fn(G) -> G>,
}

impl<F: IntoFuture, G> Operation<F, G> {
    #[doc(hidden)]
    pub fn __new(future: F) -> Self {
        Self {
            future,
            grade: PhantomData,
        }
    }

    pub(crate) fn into_future(self) -> F::IntoFuture {
        self.future.into_future()
    }
}

/// States that a future performs no tracked effects.
///
/// A function with [`#[effects]`](macro@crate::effect#effects) cannot await a future, because nobody
/// knows what it does. This turns the future into an operation that such a function accepts:
///
/// ```
/// use std::future::ready;
///
/// use efekt::{effect, untracked};
///
/// #[effect]
/// #[effects()]
/// async fn wait() -> Result<u32, String> {
///     Ok(untracked(ready(42)).await)
/// }
///
/// assert_eq!(pollster::block_on(wait().run()), Ok(42));
/// ```
///
/// **The statement is trusted.** If the future performs such an effect nevertheless, the contract of
/// the function is wrong.
pub fn untracked<F: IntoFuture>(future: F) -> Operation<F, ()> {
    Operation::__new(future)
}
