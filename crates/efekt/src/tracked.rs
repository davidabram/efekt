use core::marker::PhantomData;

use crate::{Computation, Effect, Operation};

/// The environment of a function with [`#[effects]`](macro@crate::effect#effects).
///
/// In such a function, `env` provides the required services, but not the environment itself. It
/// implements no accessor trait, so it cannot run an effect or be passed to other functions. This is
/// what makes the contract complete: the function can only use the environment through `.await`.
///
/// Effects that are awaited directly run in the environment as usual. An effect that is received as
/// an argument needs [`provide_to`](Self::provide_to).
pub struct Tracked<'a, R>(&'a R);

impl<'a, R> Tracked<'a, R> {
    #[doc(hidden)]
    pub fn __new(env: &'a R) -> Self {
        Self(env)
    }

    /// Provides a copy of the environment to an effect, and returns the operation that runs it.
    ///
    /// An effect that is received as an argument needs the environment by value, and the function
    /// has to name its type:
    ///
    /// ```
    /// use efekt::{Computation, Effect, effect, grade};
    ///
    /// struct Read;
    ///
    /// #[effect(env = "env: R")]
    /// #[effects(Read = at_most(1))]
    /// async fn unless_cached<R: Copy>(
    ///     cached: Option<u64>,
    ///     load: Effect<
    ///         impl Computation<R, Output = u64, Error = String, Grade = grade!(Read = exactly(1))>,
    ///     >,
    /// ) -> Result<u64, String> {
    ///     match cached {
    ///         Some(value) => Ok(value),
    ///         None => env.provide_to(load).await,
    ///     }
    /// }
    /// ```
    pub fn provide_to<C>(
        &self,
        effect: Effect<C>,
    ) -> Operation<impl Future<Output = Result<C::Output, C::Error>>, C::Grade>
    where
        R: Clone,
        C: Computation<R>,
    {
        Operation::__new(effect.run_with(self.0.clone()))
    }
}

impl<R> Clone for Tracked<'_, R> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<R> Copy for Tracked<'_, R> {}

/// The service with the key `K`, whose declaration has no `#[emits]`.
///
/// A function with [`#[effects]`](macro@crate::effect#effects) can require such a service for the
/// effects that it awaits, but cannot call its methods.
pub struct ServiceWithoutEmits<K>(PhantomData<fn() -> K>);

impl<K> ServiceWithoutEmits<K> {
    #[doc(hidden)]
    #[must_use]
    pub fn __new() -> Self {
        Self(PhantomData)
    }
}

impl<K> Clone for ServiceWithoutEmits<K> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<K> Copy for ServiceWithoutEmits<K> {}

/// A method of the service `S` that is not asynchronous.
pub struct Method<S>(PhantomData<fn() -> S>);

/// What a method without `#[emits]` has to implement, which none does.
#[diagnostic::on_unimplemented(
    message = "cannot establish the effect count: this method has no `#[emits(...)]`",
    label = "nothing is known about the effects of this method",
    note = "`#[emits()]` in the declaration of the service states that a method performs no tracked \
            effects"
)]
pub trait Annotated {}
