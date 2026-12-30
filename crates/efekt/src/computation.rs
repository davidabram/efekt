use core::pin::Pin;
use core::task::{Context, Poll, ready};

use pin_project_lite::pin_project;

use crate::Effect;

const COMPLETED: &str = "an effect was polled after it completed";

/// What an [`Effect`] contains: a computation that needs an environment `R`.
///
/// Functions that return effects name this trait to state their requirements, output and error:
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
/// The constructors and combinators of [`Effect`] provide every implementation. There is no need to
/// implement this trait or to call its method.
pub trait Computation<R> {
    /// The value that the computation produces when it succeeds.
    type Output;

    /// The value that the computation produces when it fails.
    type Error;

    /// Continues the computation.
    ///
    /// `env` contains the environment when the computation starts and when it completes. In between,
    /// the computation may own it.
    fn poll(
        self: Pin<&mut Self>,
        env: &mut Option<R>,
        cx: &mut Context<'_>,
    ) -> Poll<Result<Self::Output, Self::Error>>;
}

pin_project! {
    pub(crate) struct Immediate<F> {
        f: Option<F>,
    }
}

impl<F> Immediate<F> {
    pub(crate) fn new(f: F) -> Self {
        Self { f: Some(f) }
    }
}

impl<R, A, E, F> Computation<R> for Immediate<F>
where
    F: FnOnce() -> Result<A, E>,
{
    type Output = A;
    type Error = E;

    fn poll(self: Pin<&mut Self>, _: &mut Option<R>, _: &mut Context<'_>) -> Poll<Result<A, E>> {
        let f = self.project().f.take().expect(COMPLETED);
        Poll::Ready(f())
    }
}

pin_project! {
    #[project = SuspendedProjection]
    pub(crate) enum Suspended<F, X> {
        Start { f: Option<F> },
        Running { #[pin] future: X },
    }
}

impl<F, X> Suspended<F, X> {
    pub(crate) fn new<R>(f: F) -> Self
    where
        F: FnOnce(R) -> X,
    {
        Self::Start { f: Some(f) }
    }
}

impl<R, A, E, F, X> Computation<R> for Suspended<F, X>
where
    F: FnOnce(R) -> X,
    X: Future<Output = (R, Result<A, E>)>,
{
    type Output = A;
    type Error = E;

    fn poll(
        mut self: Pin<&mut Self>,
        env: &mut Option<R>,
        cx: &mut Context<'_>,
    ) -> Poll<Result<A, E>> {
        loop {
            let future = match self.as_mut().project() {
                SuspendedProjection::Start { f } => {
                    let f = f.take().expect(COMPLETED);
                    f(env.take().expect(COMPLETED))
                }
                SuspendedProjection::Running { future } => {
                    let (returned, result) = ready!(future.poll(cx));
                    *env = Some(returned);
                    return Poll::Ready(result);
                }
            };
            self.set(Self::Running { future });
        }
    }
}

pin_project! {
    pub(crate) struct Map<C, F> {
        #[pin]
        computation: C,
        f: Option<F>,
    }
}

impl<C, F> Map<C, F> {
    pub(crate) fn new(computation: C, f: F) -> Self {
        Self {
            computation,
            f: Some(f),
        }
    }
}

impl<R, C, B, F> Computation<R> for Map<C, F>
where
    C: Computation<R>,
    F: FnOnce(C::Output) -> B,
{
    type Output = B;
    type Error = C::Error;

    fn poll(
        self: Pin<&mut Self>,
        env: &mut Option<R>,
        cx: &mut Context<'_>,
    ) -> Poll<Result<B, C::Error>> {
        let this = self.project();
        let result = ready!(this.computation.poll(env, cx));
        Poll::Ready(result.map(this.f.take().expect(COMPLETED)))
    }
}

pin_project! {
    pub(crate) struct MapErr<C, F> {
        #[pin]
        computation: C,
        f: Option<F>,
    }
}

impl<C, F> MapErr<C, F> {
    pub(crate) fn new(computation: C, f: F) -> Self {
        Self {
            computation,
            f: Some(f),
        }
    }
}

impl<R, C, E, F> Computation<R> for MapErr<C, F>
where
    C: Computation<R>,
    F: FnOnce(C::Error) -> E,
{
    type Output = C::Output;
    type Error = E;

    fn poll(
        self: Pin<&mut Self>,
        env: &mut Option<R>,
        cx: &mut Context<'_>,
    ) -> Poll<Result<C::Output, E>> {
        let this = self.project();
        let result = ready!(this.computation.poll(env, cx));
        Poll::Ready(result.map_err(this.f.take().expect(COMPLETED)))
    }
}

pub(crate) trait Continuation<T> {
    type Computation;

    fn resume(self, value: T) -> Self::Computation;
}

impl<T, C, F> Continuation<T> for F
where
    F: FnOnce(T) -> Effect<C>,
{
    type Computation = C;

    fn resume(self, value: T) -> C {
        self(value).into_computation()
    }
}

pin_project! {
    #[project = AndThenProjection]
    pub(crate) enum AndThen<C, F, A>
    where
        F: Continuation<A>,
    {
        First { #[pin] first: C, next: Option<F> },
        Second { #[pin] second: F::Computation },
    }
}

impl<C, F, A> AndThen<C, F, A>
where
    F: Continuation<A>,
{
    pub(crate) fn new(first: C, next: F) -> Self {
        Self::First {
            first,
            next: Some(next),
        }
    }
}

impl<R, C, F> Computation<R> for AndThen<C, F, C::Output>
where
    C: Computation<R>,
    F: Continuation<C::Output, Computation: Computation<R, Error = C::Error>>,
{
    type Output = <F::Computation as Computation<R>>::Output;
    type Error = C::Error;

    fn poll(
        mut self: Pin<&mut Self>,
        env: &mut Option<R>,
        cx: &mut Context<'_>,
    ) -> Poll<Result<Self::Output, C::Error>> {
        loop {
            let second = match self.as_mut().project() {
                AndThenProjection::First { first, next } => match ready!(first.poll(env, cx)) {
                    Ok(value) => next.take().expect(COMPLETED).resume(value),
                    Err(error) => return Poll::Ready(Err(error)),
                },
                AndThenProjection::Second { second } => return second.poll(env, cx),
            };
            self.set(Self::Second { second });
        }
    }
}

pin_project! {
    #[project = OrElseProjection]
    pub(crate) enum OrElse<C, F, E>
    where
        F: Continuation<E>,
    {
        First { #[pin] first: C, recover: Option<F> },
        Second { #[pin] second: F::Computation },
    }
}

impl<C, F, E> OrElse<C, F, E>
where
    F: Continuation<E>,
{
    pub(crate) fn new(first: C, recover: F) -> Self {
        Self::First {
            first,
            recover: Some(recover),
        }
    }
}

impl<R, C, F> Computation<R> for OrElse<C, F, C::Error>
where
    C: Computation<R>,
    F: Continuation<C::Error, Computation: Computation<R, Output = C::Output>>,
{
    type Output = C::Output;
    type Error = <F::Computation as Computation<R>>::Error;

    fn poll(
        mut self: Pin<&mut Self>,
        env: &mut Option<R>,
        cx: &mut Context<'_>,
    ) -> Poll<Result<C::Output, Self::Error>> {
        loop {
            let second = match self.as_mut().project() {
                OrElseProjection::First { first, recover } => match ready!(first.poll(env, cx)) {
                    Ok(value) => return Poll::Ready(Ok(value)),
                    Err(error) => recover.take().expect(COMPLETED).resume(error),
                },
                OrElseProjection::Second { second } => return second.poll(env, cx),
            };
            self.set(Self::Second { second });
        }
    }
}

pin_project! {
    #[project = ZipProjection]
    pub(crate) enum Zip<C, D, A> {
        First { #[pin] first: C, second: Option<D> },
        Second { output: Option<A>, #[pin] second: D },
    }
}

impl<C, D, A> Zip<C, D, A> {
    pub(crate) fn new(first: C, second: D) -> Self {
        Self::First {
            first,
            second: Some(second),
        }
    }
}

impl<R, C, D> Computation<R> for Zip<C, D, C::Output>
where
    C: Computation<R>,
    D: Computation<R, Error = C::Error>,
{
    type Output = (C::Output, D::Output);
    type Error = C::Error;

    fn poll(
        mut self: Pin<&mut Self>,
        env: &mut Option<R>,
        cx: &mut Context<'_>,
    ) -> Poll<Result<Self::Output, C::Error>> {
        loop {
            let (output, second) = match self.as_mut().project() {
                ZipProjection::First { first, second } => match ready!(first.poll(env, cx)) {
                    Ok(output) => (Some(output), second.take().expect(COMPLETED)),
                    Err(error) => return Poll::Ready(Err(error)),
                },
                ZipProjection::Second { output, second } => {
                    let result = ready!(second.poll(env, cx));
                    let first = output.take().expect(COMPLETED);
                    return Poll::Ready(result.map(|second| (first, second)));
                }
            };
            self.set(Self::Second { output, second });
        }
    }
}

pin_project! {
    pub(crate) struct Provide<C, R> {
        #[pin]
        computation: C,
        env: Option<R>,
    }
}

impl<C, R> Provide<C, R> {
    pub(crate) fn new(computation: C, env: R) -> Self {
        Self {
            computation,
            env: Some(env),
        }
    }
}

impl<S, R, C> Computation<S> for Provide<C, R>
where
    C: Computation<R>,
{
    type Output = C::Output;
    type Error = C::Error;

    fn poll(
        self: Pin<&mut Self>,
        _: &mut Option<S>,
        cx: &mut Context<'_>,
    ) -> Poll<Result<C::Output, C::Error>> {
        Future::poll(self, cx)
    }
}

impl<R, C> Future for Provide<C, R>
where
    C: Computation<R>,
{
    type Output = Result<C::Output, C::Error>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let this = self.project();
        this.computation.poll(this.env, cx)
    }
}
