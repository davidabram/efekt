#[cfg(test)]
mod tests;

/// A lazy computation that borrows an environment and asynchronously produces a [`Result`].
///
/// `F` is an `AsyncFnOnce(&R) -> Result<A, E>`, where `A` is the output, `E` the typed error and `R`
/// the environment. Functions that return effects name it with `impl`:
///
/// ```
/// use efekt::Effect;
///
/// fn answer<R>() -> Effect<impl AsyncFnOnce(&R) -> Result<u32, String>> {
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
/// # Limitations
///
/// - The future returned by `run` is not provably [`Send`], because stable Rust cannot express that
///   bound for `AsyncFnOnce`. The effect itself is `Send` when its captures are, so it can move to
///   another thread and run there.
/// - The output cannot borrow from the environment. It can borrow from anything else, but needs a
///   named lifetime, because an elided one in `AsyncFnOnce(&R) -> Result<&str, E>` is that of `&R`.
#[must_use = "effects do nothing until they are run"]
pub struct Effect<F>(F);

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
    pub fn succeed<R, A, E>(value: A) -> Effect<impl AsyncFnOnce(&R) -> Result<A, E>> {
        Effect(async move |_: &R| Ok(value))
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
    pub fn fail<R, A, E>(error: E) -> Effect<impl AsyncFnOnce(&R) -> Result<A, E>> {
        Effect(async move |_: &R| Err(error))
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
    ) -> Effect<impl AsyncFnOnce(&R) -> Result<A, E>> {
        Effect(async move |_: &R| f())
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
    ) -> Effect<impl AsyncFnOnce(&R) -> Result<A, E>> {
        Effect(async move |_: &R| f().await)
    }

    /// Creates an effect from an asynchronous computation that uses the environment.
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
    /// This allows branches and loops whose effects have different types:
    ///
    /// ```
    /// use efekt::Effect;
    ///
    /// fn halve<R>(value: u32) -> Effect<impl AsyncFnOnce(&R) -> Result<u32, String>> {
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
    pub fn from_env<R, A, E, F>(f: F) -> Effect<F>
    where
        F: AsyncFnOnce(&R) -> Result<A, E>,
    {
        Effect(f)
    }
}

impl<F> Effect<F> {
    /// Transforms the output and leaves a failure unchanged.
    ///
    /// ```
    /// use efekt::Effect;
    ///
    /// let program = Effect::succeed(21).map(|value| value * 2);
    ///
    /// assert_eq!(pollster::block_on(program.run()), Ok::<_, String>(42));
    /// ```
    pub fn map<R, A, B, E>(
        self,
        f: impl FnOnce(A) -> B,
    ) -> Effect<impl AsyncFnOnce(&R) -> Result<B, E>>
    where
        F: AsyncFnOnce(&R) -> Result<A, E>,
    {
        Effect(async move |env: &R| (self.0)(env).await.map(f))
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
    pub fn map_err<R, A, E, E2>(
        self,
        f: impl FnOnce(E) -> E2,
    ) -> Effect<impl AsyncFnOnce(&R) -> Result<A, E2>>
    where
        F: AsyncFnOnce(&R) -> Result<A, E>,
    {
        Effect(async move |env: &R| (self.0)(env).await.map_err(f))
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
    pub fn and_then<R, A, B, E, G>(
        self,
        next: impl FnOnce(A) -> Effect<G>,
    ) -> Effect<impl AsyncFnOnce(&R) -> Result<B, E>>
    where
        F: AsyncFnOnce(&R) -> Result<A, E>,
        G: AsyncFnOnce(&R) -> Result<B, E>,
    {
        Effect(async move |env: &R| {
            let value = (self.0)(env).await?;
            (next(value).0)(env).await
        })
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
    pub fn or_else<R, A, E, E2, G>(
        self,
        recover: impl FnOnce(E) -> Effect<G>,
    ) -> Effect<impl AsyncFnOnce(&R) -> Result<A, E2>>
    where
        F: AsyncFnOnce(&R) -> Result<A, E>,
        G: AsyncFnOnce(&R) -> Result<A, E2>,
    {
        Effect(async move |env: &R| match (self.0)(env).await {
            Ok(value) => Ok(value),
            Err(error) => (recover(error).0)(env).await,
        })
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
    pub fn zip<R, A, B, E, G>(
        self,
        other: Effect<G>,
    ) -> Effect<impl AsyncFnOnce(&R) -> Result<(A, B), E>>
    where
        F: AsyncFnOnce(&R) -> Result<A, E>,
        G: AsyncFnOnce(&R) -> Result<B, E>,
    {
        Effect(async move |env: &R| {
            let first = (self.0)(env).await?;
            let second = (other.0)(env).await?;
            Ok((first, second))
        })
    }

    /// Supplies the whole environment, leaving an effect without requirements.
    ///
    /// The effect takes ownership of `env` and lends it to the computation when it runs. The result
    /// can run directly or join effects that use any other environment `S`.
    ///
    /// ```
    /// use efekt::Effect;
    ///
    /// let program = Effect::from_env(async |name: &String| Ok::<_, String>(name.len()));
    ///
    /// assert_eq!(pollster::block_on(program.provide("efekt".to_owned()).run()), Ok(5));
    /// ```
    pub fn provide<R, S, A, E>(self, env: R) -> Effect<impl AsyncFnOnce(&S) -> Result<A, E>>
    where
        F: AsyncFnOnce(&R) -> Result<A, E>,
    {
        Effect(async move |_: &S| (self.0)(&env).await)
    }

    /// Runs an effect that has no requirements.
    ///
    /// Nothing executes until the returned future is polled.
    pub async fn run<A, E>(self) -> Result<A, E>
    where
        F: AsyncFnOnce(&()) -> Result<A, E>,
    {
        (self.0)(&()).await
    }

    /// Runs an effect in a borrowed environment.
    ///
    /// Use this instead of [`provide`](Self::provide) to keep the environment, for example to
    /// inspect a test service afterwards or to run several effects in it.
    ///
    /// ```
    /// use efekt::Effect;
    ///
    /// let name = "efekt".to_owned();
    /// let program = Effect::from_env(async |name: &String| Ok::<_, String>(name.len()));
    ///
    /// assert_eq!(pollster::block_on(program.run_with(&name)), Ok(name.len()));
    /// ```
    pub async fn run_with<R, A, E>(self, env: &R) -> Result<A, E>
    where
        F: AsyncFnOnce(&R) -> Result<A, E>,
    {
        (self.0)(env).await
    }
}
