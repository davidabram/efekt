use crate::Computation;
use crate::computation::{
    AndThen, Depending, Immediate, Map, MapErr, OrElse, Planned, Provide, Regraded, Run, Suspended,
    Zip,
};
use crate::grade::flow::{Satisfies, Slot};
use crate::grade::{self, Ungraded};

#[cfg(test)]
mod tests;

/// A lazy computation that needs an environment and asynchronously produces a [`Result`].
///
/// `C` is a [`Computation<R>`](Computation), where `R` is the environment. Functions that return
/// effects name it with `impl`:
///
/// ```
/// use efekt::{Computation, Effect};
///
/// fn answer<R>() -> Effect<impl Computation<R, Output = u32, Error = String>> {
///     Effect::succeed(42)
/// }
/// # assert_eq!(pollster::block_on(answer().run()), Ok(42));
/// ```
///
/// An effect that is generic over `R` without bounds has no requirements.
///
/// # Laziness
///
/// Constructing, composing and providing an effect only moves values. Nothing executes until the
/// future returned by [`run`](Self::run) or [`run_with`](Self::run_with) is polled.
///
/// Execution consumes the effect. `Effect` never implements [`Clone`], so running it twice is a
/// compile error.
///
/// # Size
///
/// An effect contains what it captures, and nothing for its execution. Passing it to another effect
/// takes no more space than that. The future also contains the environment and the state of the steps
/// that are running. To keep a large environment out of it, run the effect with a reference or an
/// `Arc`.
///
/// # `Send`
///
/// Nothing in this crate requires [`Send`]. The compiler infers it, also through functions that
/// return `impl Computation`:
///
/// - The future of an effect is `Send` if the environment, everything that the effect captures and
///   everything that its async closures hold across an `.await` are `Send`.
/// - An effect that has not started is `Send` if everything that it captures is. A signature has to
///   include `Plan = impl Sized` to show that, as [`Computation`] describes.
/// - [`from_env`](Self::from_env) lends the environment across an `.await`, so it also needs the
///   environment to be [`Sync`].
///
/// ```
/// use efekt::Effect;
///
/// fn assert_send<T: Send>(value: T) -> T {
///     value
/// }
///
/// let future = assert_send(Effect::succeed(20).map(|value| value + 1).run());
///
/// assert_eq!(pollster::block_on(future), Ok::<_, String>(21));
/// ```
///
/// Effects that are not `Send` run on any executor that does not require it:
///
/// ```
/// use std::rc::Rc;
///
/// use efekt::Effect;
///
/// let program = Effect::succeed(Rc::new(20)).map(|value| *value + 1);
///
/// assert_eq!(pollster::block_on(program.run()), Ok::<_, String>(21));
/// ```
///
/// # Limitations
///
/// - The output cannot borrow from the environment. It can borrow from anything else.
/// - The compiler limits how deeply effects can nest. By default, that is about 19 levels of
///   functions with [`#[effect]`](macro@crate::effect) that await each other, 11 levels of
///   [`from_env`](Self::from_env), or 50 combinators in a row. A program that exceeds the limit needs
///   a higher `#![recursion_limit]`.
/// - Full debug information takes the compiler exponentially long for effects that are passed to
///   other effects. More than ten levels of those need `debug = "line-tables-only"` in the profile.
#[must_use = "effects do nothing until they are run"]
pub struct Effect<C: Planned>(C::Plan);

impl Effect<()> {
    /// Creates an effect that succeeds with `value`.
    ///
    /// Like [`Ok`], this leaves the error type to be inferred.
    ///
    /// ```
    /// use efekt::Effect;
    ///
    /// let result: Result<u32, String> = pollster::block_on(Effect::succeed(42).run());
    ///
    /// assert_eq!(result, Ok(42));
    /// ```
    pub fn succeed<R, A, E>(
        value: A,
    ) -> Effect<impl Computation<R, Output = A, Error = E, Plan = impl Sized, Grade = ()>> {
        Effect::<Immediate<_, _, ()>>(move || Ok(value))
    }

    /// Creates an effect that fails with `error`.
    ///
    /// Like [`Err`], this leaves the output type to be inferred.
    ///
    /// ```
    /// use efekt::Effect;
    ///
    /// let result: Result<u32, &str> = pollster::block_on(Effect::fail("invalid").run());
    ///
    /// assert_eq!(result, Err("invalid"));
    /// ```
    pub fn fail<R, A, E>(
        error: E,
    ) -> Effect<impl Computation<R, Output = A, Error = E, Plan = impl Sized, Grade = ()>> {
        Effect::<Immediate<_, _, ()>>(move || Err(error))
    }

    /// Creates an effect from a synchronous computation.
    ///
    /// ```
    /// use efekt::Effect;
    ///
    /// let program = Effect::from_fn(|| "42".parse::<u32>());
    ///
    /// assert_eq!(pollster::block_on(program.run()), Ok(42));
    /// ```
    pub fn from_fn<R, A, E>(
        f: impl FnOnce() -> Result<A, E>,
    ) -> Effect<impl Computation<R, Output = A, Error = E, Plan = impl Sized>> {
        Effect::<Immediate<_, _, Ungraded>>(f)
    }

    /// Creates an effect from an asynchronous computation.
    ///
    /// ```
    /// use efekt::Effect;
    ///
    /// async fn fetch(id: u32) -> Result<u32, String> {
    ///     Ok(id * 2)
    /// }
    ///
    /// let program = Effect::from_async(async || fetch(21).await);
    ///
    /// assert_eq!(pollster::block_on(program.run()), Ok(42));
    /// ```
    pub fn from_async<R, A, E>(
        f: impl AsyncFnOnce() -> Result<A, E>,
    ) -> Effect<impl Computation<R, Output = A, Error = E, Plan = impl Sized>> {
        suspended(move |env: R, _| async move {
            let result = f().await;
            (env, result)
        })
    }

    /// Creates an effect from an asynchronous computation that uses the environment.
    ///
    /// The effect only contains what the closure captures. While it runs, it also contains the
    /// environment, which the closure borrows.
    ///
    /// Annotate the closure's parameter as a reference, so that it accepts any lifetime.
    ///
    /// ```
    /// use efekt::Effect;
    ///
    /// struct Config {
    ///     retries: u32,
    /// }
    ///
    /// let program = Effect::from_env(async |config: &Config| Ok::<_, String>(config.retries));
    ///
    /// assert_eq!(pollster::block_on(program.provide(Config { retries: 3 }).run()), Ok(3));
    /// ```
    ///
    /// Inside the closure, [`run_with`](Self::run_with) runs other effects in the same environment.
    /// This allows branches and loops whose effects have different types. An effect that was received
    /// as an argument needs `R` itself, so running it here requires `R: Clone` and `env.clone()`.
    /// References and `Arc`s satisfy that without cloning any service.
    ///
    /// ```
    /// use efekt::{Computation, Effect};
    ///
    /// fn halve<R>(value: u32) -> Effect<impl Computation<R, Output = u32, Error = String>> {
    ///     Effect::from_env(async move |env: &R| {
    ///         if value % 2 == 0 {
    ///             Effect::succeed(value / 2).run_with(env).await
    ///         } else {
    ///             Effect::fail(format!("{value} is odd")).run_with(env).await
    ///         }
    ///     })
    /// }
    ///
    /// assert_eq!(pollster::block_on(halve(4).run()), Ok(2));
    /// assert_eq!(pollster::block_on(halve(3).run()), Err("3 is odd".to_owned()));
    /// ```
    pub fn from_env<R, A, E>(
        f: impl AsyncFnOnce(&R) -> Result<A, E>,
    ) -> Effect<impl Computation<R, Output = A, Error = E, Plan = impl Sized>> {
        suspended(move |env: R, _| async move {
            let result = f(&env).await;
            (env, result)
        })
    }
}

impl<C: Planned> Effect<C> {
    /// Transforms the output and leaves a failure unchanged.
    ///
    /// ```
    /// use efekt::Effect;
    ///
    /// let program = Effect::succeed(21).map(|value| value * 2);
    ///
    /// assert_eq!(pollster::block_on(program.run()), Ok::<_, String>(42));
    /// ```
    pub fn map<R, B>(
        self,
        f: impl FnOnce(C::Output) -> B,
    ) -> Effect<
        impl Computation<R, Output = B, Error = C::Error, Plan = impl Sized, Grade = C::Grade>,
    >
    where
        C: Computation<R>,
    {
        Effect::<Map<C, _>>((self.0, f))
    }

    /// Transforms the error and leaves a success unchanged.
    ///
    /// Composed effects must share an error type, and this is how to convert to it.
    ///
    /// ```
    /// use efekt::Effect;
    ///
    /// #[derive(Debug, PartialEq)]
    /// enum AppError {
    ///     Database(String),
    /// }
    ///
    /// let program = Effect::fail("offline".to_owned()).map_err(AppError::Database);
    ///
    /// assert_eq!(
    ///     pollster::block_on(program.run()),
    ///     Err::<(), _>(AppError::Database("offline".to_owned())),
    /// );
    /// ```
    pub fn map_err<R, E>(
        self,
        f: impl FnOnce(C::Error) -> E,
    ) -> Effect<
        impl Computation<R, Output = C::Output, Error = E, Plan = impl Sized, Grade = C::Grade>,
    >
    where
        C: Computation<R>,
    {
        Effect::<MapErr<C, _>>((self.0, f))
    }

    /// Runs this effect, then the effect that `next` builds from its output.
    ///
    /// If this effect fails, `next` is not called.
    ///
    /// ```
    /// use efekt::Effect;
    ///
    /// let program = Effect::succeed("42").and_then(|text| Effect::from_fn(|| text.parse::<u32>()));
    ///
    /// assert_eq!(pollster::block_on(program.run()), Ok(42));
    /// ```
    #[expect(clippy::type_complexity, reason = "the signature states every part")]
    pub fn and_then<R, D>(
        self,
        next: impl FnOnce(C::Output) -> Effect<D>,
    ) -> Effect<
        impl Computation<
            R,
            Output = D::Output,
            Error = C::Error,
            Plan = impl Sized,
            Grade = grade::AndThen<C::Grade, D::Grade>,
        >,
    >
    where
        C: Computation<R>,
        D: Computation<R, Error = C::Error>,
    {
        Effect::<AndThen<C, _, D>>((self.0, next))
    }

    /// Runs this effect and, if it fails, the effect that `recover` builds from its error.
    ///
    /// If this effect succeeds, `recover` is not called. The recovery may have another error type.
    ///
    /// ```
    /// use efekt::Effect;
    ///
    /// let program = Effect::fail("missing").or_else(|_| Effect::succeed(0));
    ///
    /// assert_eq!(pollster::block_on(program.run()), Ok::<_, String>(0));
    /// ```
    #[expect(clippy::type_complexity, reason = "the signature states every part")]
    pub fn or_else<R, D>(
        self,
        recover: impl FnOnce(C::Error) -> Effect<D>,
    ) -> Effect<
        impl Computation<
            R,
            Output = C::Output,
            Error = D::Error,
            Plan = impl Sized,
            Grade = grade::OrElse<C::Grade, D::Grade>,
        >,
    >
    where
        C: Computation<R>,
        D: Computation<R, Output = C::Output>,
    {
        Effect::<OrElse<C, _, D>>((self.0, recover))
    }

    /// Runs this effect, then `other`, and returns both outputs.
    ///
    /// The effects run sequentially. If this effect fails, `other` does not run.
    ///
    /// ```
    /// use efekt::Effect;
    ///
    /// let program = Effect::succeed(1).zip(Effect::succeed("one"));
    ///
    /// assert_eq!(pollster::block_on(program.run()), Ok::<_, String>((1, "one")));
    /// ```
    #[expect(clippy::type_complexity, reason = "the signature states every part")]
    pub fn zip<R, D>(
        self,
        other: Effect<D>,
    ) -> Effect<
        impl Computation<
            R,
            Output = (C::Output, D::Output),
            Error = C::Error,
            Plan = impl Sized,
            Grade = grade::AndThen<C::Grade, D::Grade>,
        >,
    >
    where
        C: Computation<R>,
        D: Computation<R, Error = C::Error>,
    {
        Effect::<Zip<C, D, C::Output>>((self.0, other.0))
    }

    /// Supplies the whole environment, leaving an effect without requirements.
    ///
    /// The effect takes ownership of `env`, which does not need to be [`Clone`]. The result can run
    /// directly or join effects that use any other environment `S`.
    ///
    /// ```
    /// use efekt::Effect;
    ///
    /// let program = Effect::from_env(async |name: &String| Ok::<_, String>(name.len()));
    ///
    /// assert_eq!(pollster::block_on(program.provide("efekt".to_owned()).run()), Ok(5));
    /// ```
    pub fn provide<R, S>(
        self,
        env: R,
    ) -> Effect<
        impl Computation<S, Output = C::Output, Error = C::Error, Plan = impl Sized, Grade = C::Grade>,
    >
    where
        C: Computation<R>,
    {
        Effect::<Provide<C, R, S>>((self.0, env))
    }

    /// Replaces the grade by a contract that it fulfills.
    ///
    /// Combinators preserve what is known about their parts, but the resulting grade spells out every
    /// step. This checks it against a contract that a signature can state:
    ///
    /// ```
    /// use efekt::{Computation, Effect, effect, grade};
    ///
    /// struct Read;
    ///
    /// # #[efekt::service]
    /// # trait Database { #[emits(Read)] async fn find(&self, id: u64) -> Result<u64, String>; }
    /// #[effect]
    /// #[requires(Database)]
    /// #[effects(Read = exactly(1))]
    /// async fn load(id: u64) -> Result<u64, String> {
    ///     env.database().find(id).await
    /// }
    ///
    /// fn follow<R: HasDatabase>(
    ///     id: u64,
    /// ) -> Effect<
    ///     impl Computation<R, Output = u64, Error = String, Grade = grade!(Read = between(1, 2))>,
    /// > {
    ///     load(id).and_then(load).check_grade()
    /// }
    /// ```
    ///
    /// The second effect does not run if the first one fails, so `exactly(2)` would not compile. It is
    /// right for a success, as in `grade!(on_ok(Read = exactly(2)), on_err(Read = between(1, 2)))`.
    ///
    /// A contract can only be weaker than the grade. If the grade has the same bound for both outcomes,
    /// neither can become more precise than that.
    pub fn check_grade<R, G, I>(
        self,
    ) -> Effect<
        impl Computation<R, Output = C::Output, Error = C::Error, Plan = impl Sized, Grade = G>,
    >
    where
        C: Computation<R>,
        Self: Satisfies<G, I>,
    {
        Effect::<Regraded<C, G>>(self.0)
    }

    /// Replaces the grade by a contract that nothing checks.
    ///
    /// This is how an effect that is not written with [`#[effect]`](macro@crate::effect) gets a grade
    /// if the compiler does not know one. **The contract is trusted**, like `#[emits]` on a service
    /// method. If it is wrong, so are the contracts of all functions that use the effect. Prefer
    /// [`check_grade`](Self::check_grade) wherever it compiles.
    ///
    /// ```
    /// use efekt::{Computation, Effect, grade};
    ///
    /// struct Log;
    ///
    /// fn log<R>(
    ///     message: &str,
    /// ) -> Effect<impl Computation<R, Output = (), Error = String, Grade = grade!(Log = exactly(1))>> {
    ///     Effect::from_fn(move || Ok(println!("{message}"))).assume_grade()
    /// }
    /// # assert_eq!(pollster::block_on(log("hello").run()), Ok(()));
    /// ```
    pub fn assume_grade<R, G>(
        self,
    ) -> Effect<
        impl Computation<R, Output = C::Output, Error = C::Error, Plan = impl Sized, Grade = G>,
    >
    where
        C: Computation<R>,
    {
        Effect::<Regraded<C, G>>(self.0)
    }

    /// Runs an effect that has no requirements.
    ///
    /// Nothing executes until the returned future is polled.
    pub fn run(self) -> impl Future<Output = Result<C::Output, C::Error>>
    where
        C: Computation<()>,
    {
        self.run_with(())
    }

    /// Runs an effect in the environment `env`.
    ///
    /// The environment is any value that meets the requirements. Pass a reference to keep the
    /// environment, for example to inspect a test service afterwards or to run several effects in it.
    /// A reference provides the same services as the environment itself:
    ///
    /// ```
    /// use efekt::{Computation, Effect, Environment, service};
    ///
    /// #[service]
    /// trait Name {
    ///     fn name(&self) -> &str;
    /// }
    ///
    /// impl Name for String {
    ///     fn name(&self) -> &str {
    ///         self
    ///     }
    /// }
    ///
    /// #[derive(Environment)]
    /// struct App {
    ///     #[provides(Name)]
    ///     name: String,
    /// }
    ///
    /// fn length<R: HasName>() -> Effect<impl Computation<R, Output = usize, Error = String>> {
    ///     Effect::from_env(async |env: &R| Ok(env.name().name().len()))
    /// }
    ///
    /// let app = App { name: "efekt".to_owned() };
    ///
    /// assert_eq!(pollster::block_on(length().run_with(&app)), Ok(app.name.len()));
    /// ```
    ///
    /// Nothing executes until the returned future is polled.
    pub fn run_with<R>(self, env: R) -> impl Future<Output = Result<C::Output, C::Error>>
    where
        C: Computation<R>,
    {
        Run::new(self.start(env))
    }

    pub(crate) fn start<R>(self, env: R) -> C
    where
        C: Computation<R>,
    {
        C::start(self.0, env)
    }
}

/// Creates an effect from a function that builds the future of the effect.
///
/// The function runs when the effect starts, which is before it is polled. It must not do anything
/// but create the future.
pub fn suspended<R, A, E, F, X>(f: F) -> Effect<Suspended<F, R>>
where
    F: FnOnce(R, Slot<Ungraded>) -> X,
    X: Future<Output = (R, Result<A, E>)>,
{
    Effect(f)
}

/// Creates an effect with the grade `C`, which the function `f` has to check.
///
/// The function receives a slot for `C`. So whatever it compares with its operations is what callers see.
pub fn graded<C, R, A, E, F, X>(f: F) -> Effect<Suspended<F, R, C>>
where
    F: FnOnce(R, Slot<C>) -> X,
    X: Future<Output = (R, Result<A, E>)>,
{
    Effect(f)
}

/// Like [`graded`], for a contract `C` that depends on the parameters `P` of a function.
pub fn depending<P, C, R, A, E, F, X>(f: F) -> Effect<Depending<F, R, P, C>>
where
    F: FnOnce(R, Slot<C>) -> X,
    X: Future<Output = (R, Result<A, E>)>,
{
    Effect(f)
}
