use core::marker::PhantomData;
use core::pin::Pin;
use core::task::{Context, Poll, ready};

use pin_project_lite::pin_project;

use crate::Effect;
use crate::grade::flow::Slot;
use crate::grade::{self, Depends, Ungraded};

const COMPLETED: &str = "an effect was polled after it completed";

/// A computation that can be described before it starts.
///
/// This is the part of [`Computation`] that does not depend on the environment. There is no need to
/// implement this trait.
pub trait Planned: Sized {
    /// Everything that the computation captures, and nothing that it needs while it runs.
    type Plan;

    /// How often each effect occurs, as one of the types in [`grade`](mod@crate::grade).
    ///
    /// Nobody knows the grade of an effect whose signature leaves it out, so functions with a
    /// contract do not accept it.
    type Grade;
}

/// Gives [`Effect::succeed`] and the other constructors a type to belong to.
impl Planned for () {
    type Plan = ();
    type Grade = ();
}

/// A computation that runs in an environment `R`.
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
/// implement this trait or to call its methods.
///
/// # Effects that are sent before they run
///
/// The type `impl Computation` is the computation while it runs. An [`Effect`] contains only the
/// [`Plan`](Planned::Plan) for it. The compiler infers from the signature above whether the future of
/// the effect is [`Send`], but it does not look at a plan that the signature leaves out. Add
/// `Plan = impl Sized` to functions whose effects have to be `Send` before they run, for example
/// because they are passed to other effects:
///
/// ```
/// use efekt::{Computation, Effect};
///
/// fn answer<R>() -> Effect<impl Computation<R, Output = u32, Error = String, Plan = impl Sized>> {
///     Effect::succeed(42)
/// }
///
/// let program = answer();
/// let result = std::thread::spawn(|| pollster::block_on(program.run())).join();
///
/// assert_eq!(result.unwrap(), Ok(42));
/// ```
///
/// This does not promise that the effect is `Send`. It lets the compiler see whether it is, as
/// [`#[effect]`](macro@crate::effect) always does.
///
/// # Effects with a grade
///
/// `Grade = grade!(...)` states how often the effect performs others, as
/// [`grade!`](macro@crate::grade) describes.
pub trait Computation<R>: Planned {
    /// The value that the computation produces when it succeeds.
    type Output;

    /// The value that the computation produces when it fails.
    type Error;

    /// Creates the computation, which owns the environment until it completes.
    ///
    /// This only moves values. Nothing executes until the computation is polled.
    fn start(plan: Self::Plan, env: R) -> Self;

    /// Continues the computation.
    ///
    /// When it completes, it returns the environment through `env`.
    fn poll(
        self: Pin<&mut Self>,
        env: &mut Option<R>,
        cx: &mut Context<'_>,
    ) -> Poll<Result<Self::Output, Self::Error>>;
}

pin_project! {
    pub struct Immediate<F, R, G> {
        start: Option<(F, R)>,
        grade: PhantomData<fn() -> G>,
    }
}

impl<F, R, G> Planned for Immediate<F, R, G> {
    type Plan = F;
    type Grade = G;
}

impl<R, A, E, F, G> Computation<R> for Immediate<F, R, G>
where
    F: FnOnce() -> Result<A, E>,
{
    type Output = A;
    type Error = E;

    fn start(f: F, env: R) -> Self {
        Self {
            start: Some((f, env)),
            grade: PhantomData,
        }
    }

    fn poll(self: Pin<&mut Self>, env: &mut Option<R>, _: &mut Context<'_>) -> Poll<Result<A, E>> {
        let (f, returned) = self.project().start.take().expect(COMPLETED);
        *env = Some(returned);
        Poll::Ready(f())
    }
}

/// Builds a future that returns the environment when it completes.
///
/// `G` is the grade that the effect states. The function receives a slot for it, to check it.
///
/// [`Suspended`] finds the type of the future through this trait instead of a type parameter. Both
/// the function and its future are named after everything that surrounds them. If a type mentioned
/// both, its name would double with every effect that is passed to another one, and so would the
/// time to generate debug information.
pub trait Build<R, G> {
    type Output;
    type Error;
    type Future: Future<Output = (R, Result<Self::Output, Self::Error>)>;

    fn build(self, env: R) -> Self::Future;
}

impl<R, G, A, E, F, X> Build<R, G> for F
where
    F: FnOnce(R, Slot<G>) -> X,
    X: Future<Output = (R, Result<A, E>)>,
{
    type Output = A;
    type Error = E;
    type Future = X;

    fn build(self, env: R) -> X {
        self(env, Slot::NEW)
    }
}

pin_project! {
    pub struct Suspended<F, R, G = Ungraded>
    where
        F: Build<R, G>,
    {
        #[pin]
        future: F::Future,
        grade: PhantomData<fn() -> G>,
    }
}

impl<R, F: Build<R, G>, G> Planned for Suspended<F, R, G> {
    type Plan = F;
    type Grade = G;
}

pin_project! {
    /// Like [`Suspended`], with a contract `C` about the parameters `P` of a function.
    pub struct Depending<F, R, P, C>
    where
        F: Build<R, C>,
    {
        #[pin]
        future: F::Future,
        grade: PhantomData<fn() -> (P, C)>,
    }
}

impl<R, F: Build<R, C>, P, C> Planned for Depending<F, R, P, C> {
    type Plan = F;
    type Grade = Depends<P, C>;
}

/// An effect that comes from the function whose parameters its contract is about.
///
/// [`Depends`] tells what a contract means for the parameters of a function, but not for which function that
/// is true. A function without `#[effect]` could return the effect of another one, which it has called with
/// other arguments. The grade would be the same. So `#[effect]` also promises this trait, and nothing else
/// does: a type `impl Computation` only has the traits that the signature states.
#[diagnostic::on_unimplemented(
    message = "cannot tell which slices this effect is about",
    label = "the function that returns this effect has no contract of its own",
    note = "only a function with `#[effect]` and `#[effects(...)]` tells what its contract means for its \
            arguments; a `Grade` in a signature does not, because the effect can come from another function"
)]
pub trait Checked {}

impl<R, F: Build<R, C>, P, C> Checked for Depending<F, R, P, C> {}

impl<C: Planned + Checked> Checked for Effect<C> {}

impl<R, F: Build<R, G>, G> Computation<R> for Suspended<F, R, G> {
    type Output = F::Output;
    type Error = F::Error;

    fn start(f: F, env: R) -> Self {
        Self {
            future: f.build(env),
            grade: PhantomData,
        }
    }

    fn poll(
        self: Pin<&mut Self>,
        env: &mut Option<R>,
        cx: &mut Context<'_>,
    ) -> Poll<Result<F::Output, F::Error>> {
        let (returned, result) = ready!(self.project().future.poll(cx));
        *env = Some(returned);
        Poll::Ready(result)
    }
}

impl<R, F: Build<R, C>, P, C> Computation<R> for Depending<F, R, P, C> {
    type Output = F::Output;
    type Error = F::Error;

    fn start(f: F, env: R) -> Self {
        Self {
            future: f.build(env),
            grade: PhantomData,
        }
    }

    fn poll(
        self: Pin<&mut Self>,
        env: &mut Option<R>,
        cx: &mut Context<'_>,
    ) -> Poll<Result<F::Output, F::Error>> {
        let (returned, result) = ready!(self.project().future.poll(cx));
        *env = Some(returned);
        Poll::Ready(result)
    }
}

pin_project! {
    pub struct Map<C, F> {
        #[pin]
        computation: C,
        f: Option<F>,
    }
}

impl<C: Planned, F> Planned for Map<C, F> {
    type Plan = (C::Plan, F);
    type Grade = C::Grade;
}

impl<R, C, B, F> Computation<R> for Map<C, F>
where
    C: Computation<R>,
    F: FnOnce(C::Output) -> B,
{
    type Output = B;
    type Error = C::Error;

    fn start((plan, f): Self::Plan, env: R) -> Self {
        Self {
            computation: C::start(plan, env),
            f: Some(f),
        }
    }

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
    pub struct MapErr<C, F> {
        #[pin]
        computation: C,
        f: Option<F>,
    }
}

impl<C: Planned, F> Planned for MapErr<C, F> {
    type Plan = (C::Plan, F);
    type Grade = C::Grade;
}

impl<R, C, E, F> Computation<R> for MapErr<C, F>
where
    C: Computation<R>,
    F: FnOnce(C::Error) -> E,
{
    type Output = C::Output;
    type Error = E;

    fn start((plan, f): Self::Plan, env: R) -> Self {
        Self {
            computation: C::start(plan, env),
            f: Some(f),
        }
    }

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

pin_project! {
    #[project = AndThenProjection]
    pub enum AndThen<C, F, D> {
        First { #[pin] first: C, next: Option<F> },
        Second { #[pin] second: D },
    }
}

impl<C: Planned, F, D: Planned> Planned for AndThen<C, F, D> {
    type Plan = (C::Plan, F);
    type Grade = grade::AndThen<C::Grade, D::Grade>;
}

impl<R, C, F, D> Computation<R> for AndThen<C, F, D>
where
    C: Computation<R>,
    D: Computation<R, Error = C::Error>,
    F: FnOnce(C::Output) -> Effect<D>,
{
    type Output = D::Output;
    type Error = C::Error;

    fn start((plan, next): Self::Plan, env: R) -> Self {
        Self::First {
            first: C::start(plan, env),
            next: Some(next),
        }
    }

    fn poll(
        mut self: Pin<&mut Self>,
        env: &mut Option<R>,
        cx: &mut Context<'_>,
    ) -> Poll<Result<D::Output, C::Error>> {
        loop {
            let second = match self.as_mut().project() {
                AndThenProjection::First { first, next } => match ready!(first.poll(env, cx)) {
                    Ok(value) => next.take().expect(COMPLETED)(value).start(take(env)),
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
    pub enum OrElse<C, F, D> {
        First { #[pin] first: C, recover: Option<F> },
        Second { #[pin] second: D },
    }
}

impl<C: Planned, F, D: Planned> Planned for OrElse<C, F, D> {
    type Plan = (C::Plan, F);
    type Grade = grade::OrElse<C::Grade, D::Grade>;
}

impl<R, C, F, D> Computation<R> for OrElse<C, F, D>
where
    C: Computation<R>,
    D: Computation<R, Output = C::Output>,
    F: FnOnce(C::Error) -> Effect<D>,
{
    type Output = C::Output;
    type Error = D::Error;

    fn start((plan, recover): Self::Plan, env: R) -> Self {
        Self::First {
            first: C::start(plan, env),
            recover: Some(recover),
        }
    }

    fn poll(
        mut self: Pin<&mut Self>,
        env: &mut Option<R>,
        cx: &mut Context<'_>,
    ) -> Poll<Result<C::Output, D::Error>> {
        loop {
            let second = match self.as_mut().project() {
                OrElseProjection::First { first, recover } => match ready!(first.poll(env, cx)) {
                    Ok(value) => return Poll::Ready(Ok(value)),
                    Err(error) => recover.take().expect(COMPLETED)(error).start(take(env)),
                },
                OrElseProjection::Second { second } => return second.poll(env, cx),
            };
            self.set(Self::Second { second });
        }
    }
}

pin_project! {
    #[project = ZipProjection]
    pub enum Zip<C, D, A>
    where
        D: Planned,
    {
        First { #[pin] first: C, second: Option<D::Plan> },
        Second { output: Option<A>, #[pin] second: D },
    }
}

impl<C: Planned, D: Planned, A> Planned for Zip<C, D, A> {
    type Plan = (C::Plan, D::Plan);
    type Grade = grade::AndThen<C::Grade, D::Grade>;
}

impl<R, C, D> Computation<R> for Zip<C, D, C::Output>
where
    C: Computation<R>,
    D: Computation<R, Error = C::Error>,
{
    type Output = (C::Output, D::Output);
    type Error = C::Error;

    fn start((first, second): Self::Plan, env: R) -> Self {
        Self::First {
            first: C::start(first, env),
            second: Some(second),
        }
    }

    fn poll(
        mut self: Pin<&mut Self>,
        env: &mut Option<R>,
        cx: &mut Context<'_>,
    ) -> Poll<Result<Self::Output, C::Error>> {
        loop {
            let (output, second) = match self.as_mut().project() {
                ZipProjection::First { first, second } => match ready!(first.poll(env, cx)) {
                    Ok(output) => {
                        let plan = second.take().expect(COMPLETED);
                        (Some(output), D::start(plan, take(env)))
                    }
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

/// Takes the environment that a computation returned when it completed.
fn take<R>(env: &mut Option<R>) -> R {
    env.take().expect(COMPLETED)
}

pin_project! {
    pub struct Provide<C, R, S> {
        #[pin]
        computation: C,
        outer: Option<S>,
        env: PhantomData<fn(R)>,
    }
}

impl<C: Planned, R, S> Planned for Provide<C, R, S> {
    type Plan = (C::Plan, R);
    type Grade = C::Grade;
}

impl<S, R, C> Computation<S> for Provide<C, R, S>
where
    C: Computation<R>,
{
    type Output = C::Output;
    type Error = C::Error;

    fn start((plan, env): Self::Plan, outer: S) -> Self {
        Self {
            computation: C::start(plan, env),
            outer: Some(outer),
            env: PhantomData,
        }
    }

    fn poll(
        self: Pin<&mut Self>,
        outer: &mut Option<S>,
        cx: &mut Context<'_>,
    ) -> Poll<Result<C::Output, C::Error>> {
        let this = self.project();
        let result = ready!(this.computation.poll(&mut None, cx));
        *outer = this.outer.take();
        Poll::Ready(result)
    }
}

pin_project! {
    pub struct Regraded<C, G> {
        #[pin]
        computation: C,
        grade: PhantomData<fn() -> G>,
    }
}

impl<C: Planned, G> Planned for Regraded<C, G> {
    type Plan = C::Plan;
    type Grade = G;
}

impl<R, C: Computation<R>, G> Computation<R> for Regraded<C, G> {
    type Output = C::Output;
    type Error = C::Error;

    fn start(plan: C::Plan, env: R) -> Self {
        Self {
            computation: C::start(plan, env),
            grade: PhantomData,
        }
    }

    fn poll(
        self: Pin<&mut Self>,
        env: &mut Option<R>,
        cx: &mut Context<'_>,
    ) -> Poll<Result<C::Output, C::Error>> {
        self.project().computation.poll(env, cx)
    }
}

pin_project! {
    /// The future of an effect.
    pub struct Run<C, R> {
        #[pin]
        computation: C,
        env: PhantomData<fn(R)>,
    }
}

impl<C, R> Run<C, R> {
    pub(crate) fn new(computation: C) -> Self {
        Self {
            computation,
            env: PhantomData,
        }
    }
}

impl<R, C> Future for Run<C, R>
where
    C: Computation<R>,
{
    type Output = Result<C::Output, C::Error>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        self.project().computation.poll(&mut None, cx)
    }
}
