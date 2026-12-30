//! An experimental effect system for Rust.
//!
//! An [`Effect`] is a lazy, asynchronous computation that needs an environment `R` and produces a
//! [`Result`]. Its type states its output, its error and its requirements:
//!
//! ```
//! use efekt::{Computation, Effect};
//!
//! fn parse<R>(input: &str) -> Effect<impl Computation<R, Output = u32, Error = String>> {
//!     Effect::from_fn(move || input.parse().map_err(|_| format!("not a number: {input}")))
//! }
//!
//! let program = parse("21").map(|value| value * 2);
//!
//! assert_eq!(pollster::block_on(program.run()), Ok(42));
//! ```
//!
//! # Requirements
//!
//! A service is an ordinary trait. [`#[service]`](macro@service) generates an accessor trait for it,
//! and a bound on `R` says that an effect needs it. `R` stays generic, so composing effects requires
//! every bound of every part. [`#[derive(Environment)]`](macro@Environment) turns a struct into an
//! environment:
//!
//! ```
//! use efekt::{Computation, Effect, Environment, service};
//!
//! #[service]
//! trait Clock {
//!     async fn now(&self) -> u64;
//! }
//!
//! fn now<R: HasClock>() -> Effect<impl Computation<R, Output = u64, Error = String>> {
//!     Effect::from_env(async |env: &R| Ok(env.clock().now().await))
//! }
//!
//! struct FixedClock(u64);
//!
//! impl Clock for FixedClock {
//!     async fn now(&self) -> u64 {
//!         self.0
//!     }
//! }
//!
//! #[derive(Environment)]
//! struct App {
//!     #[provides(Clock)]
//!     clock: FixedClock,
//! }
//!
//! let app = App { clock: FixedClock(7) };
//!
//! assert_eq!(pollster::block_on(now().run_with(&app)), Ok(7));
//! assert_eq!(pollster::block_on(now().provide(app).run()), Ok(7));
//! ```
//!
//! The compiler resolves every service. Nothing is looked up, cloned or allocated at run time.
//!
//! [`Effect::run`] supplies `()`, which provides no service, so running an effect with an
//! unmet requirement does not compile:
//!
//! ```compile_fail
//! # use efekt::{Computation, Effect};
//! # trait HasClock {}
//! # fn now<R: HasClock>() -> Effect<impl Computation<R, Output = u64, Error = String>> {
//! #     Effect::succeed(0)
//! # }
//! let result = pollster::block_on(now().run());
//! ```
//!
//! # Executors and allocation
//!
//! The crate has no runtime and works with any executor. The future of a program is [`Send`] whenever
//! its parts are, as [`Effect`] describes, so multithreaded executors can run it. Effects that are not
//! `Send` run on local ones.
//!
//! The crate is `no_std` and never allocates. It links `alloc` only with the `alloc` feature, which
//! lets an `Arc` or `Rc` of an environment provide the same services as the environment.

#![no_std]

#[cfg(feature = "alloc")]
extern crate alloc;
#[cfg(test)]
extern crate std;

mod computation;
mod effect;
mod environment;
mod outcome;
mod perform;

pub use computation::Computation;
pub use effect::Effect;
pub use environment::{Provides, Service};

/// Makes a struct provide the services in its fields.
///
/// Each `#[provides(Service)]` names a trait declared with [`#[service]`](macro@service). The struct
/// then implements the accessor trait of that service, and so do references to it:
///
/// ```
/// use efekt::{Environment, service};
///
/// #[service]
/// trait Clock {
///     fn now(&self) -> u64;
/// }
///
/// #[service]
/// trait Label {
///     fn label(&self) -> &str;
/// }
///
/// impl Clock for u64 {
///     fn now(&self) -> u64 {
///         *self
///     }
/// }
///
/// impl Label for &str {
///     fn label(&self) -> &str {
///         self
///     }
/// }
///
/// #[derive(Environment)]
/// struct App<C, L> {
///     #[provides(Clock)]
///     clock: C,
///     #[provides(Label)]
///     label: L,
///     retries: u32,
/// }
///
/// fn describe<R: HasClock + HasLabel>(env: R) -> String {
///     format!("{} at {}", env.label().label(), env.clock().now())
/// }
///
/// let app = App { clock: 7, label: "efekt", retries: 3 };
/// assert_eq!(describe(&app), "efekt at 7");
///
/// let partial = App { clock: 7, label: (), retries: 3 };
/// assert_eq!(partial.clock().now(), 7);
/// ```
///
/// Each service depends only on its own field, so `partial` above provides a `Clock` although `()`
/// is not a `Label`. Fields without `#[provides]` are ignored.
///
/// # Services
///
/// - Any path to the trait works, including `domain::Database` and a renamed import. Nothing else
///   needs to be in scope.
/// - A field whose type implements several services can provide them all:
///   `#[provides(Database, Cache)]`.
/// - An environment provides each service once.
///
/// # Limitations
///
/// - The struct needs named fields. Its generic parameters and `where` clauses are kept.
/// - If the struct and the service are public, the type of an annotated field must be public too.
/// - A service that extends another service, such as `#[service] trait PreciseClock: Clock` for the
///   `Clock` above, cannot be derived. Implement [`Provides`] by hand for it.
///
/// # Renamed dependency
///
/// The generated code refers to `::efekt`. If `Cargo.toml` gives this crate another name, such as
/// `fx`, add `extern crate fx as efekt;` to the crate root.
pub use efekt_macros::Environment;

/// What generated code refers to. It is not part of the interface of this crate.
#[doc(hidden)]
pub mod __private {
    pub use crate::outcome::Outcome;
    pub use crate::perform::Perform;
}

/// Turns an `async fn` that returns a [`Result`] into a function that returns an [`Effect`].
pub use efekt_macros::effect;

/// Declares a service, which environments provide and effects require.
///
/// The trait stays an ordinary trait. For `Database`, the macro adds:
///
/// - `HasDatabase`, an accessor trait with the associated type `Database` and the method
///   `database()`. Effects name it as a bound. Every environment that provides the service
///   implements it, and so do references to that environment.
/// - `DatabaseKey`, a type that identifies the service in [`Provides`].
///
/// ```
/// use efekt::{Computation, Effect, service};
///
/// #[service]
/// pub trait Database {
///     async fn find_user(&self, id: u64) -> Result<String, String>;
/// }
///
/// pub fn load_user<R: HasDatabase>(
///     id: u64,
/// ) -> Effect<impl Computation<R, Output = String, Error = String>> {
///     Effect::from_env(async move |env: &R| env.database().find_user(id).await)
/// }
/// ```
///
/// Method names are in snake case: `UserRepository` becomes `user_repository()` and `S3Storage`
/// becomes `s3_storage()`. `#[service(accessor = "db")]` chooses another name for the method.
///
/// # `Send`
///
/// By default, an `async fn` does not promise that its future is [`Send`], so implementations can
/// use `Rc` and other local values. An effect is still `Send` if the compiler can see that the actual
/// implementation is.
///
/// Code that is generic over the environment cannot see the implementation. If such code needs
/// `Send`, for example to spawn an effect, declare the service with `#[service(send)]`:
///
/// ```
/// use efekt::{Computation, Effect, service};
///
/// #[service(send)]
/// trait Clock {
///     async fn now(&self) -> u64;
///
///     async fn is_after(&self, time: u64) -> bool {
///         self.now().await > time
///     }
/// }
///
/// struct SystemClock;
///
/// impl Clock for SystemClock {
///     async fn now(&self) -> u64 {
///         7
///     }
/// }
///
/// fn now<R: HasClock>() -> Effect<impl Computation<R, Output = u64, Error = String>> {
///     Effect::from_env(async |env: &R| Ok(env.clock().now().await))
/// }
///
/// fn now_send<R: HasClock + Send + Sync>(env: R) -> impl Future<Output = Result<u64, String>> + Send {
///     now().run_with(env)
/// }
/// ```
///
/// This changes the trait in two ways:
///
/// - Each `async fn` returns `impl Future + Send`. Implementations can still use `async fn`. Other
///   methods do not change.
/// - [`Sync`] becomes a supertrait. A future that uses `&self` is `Send` only if the service is
///   `Sync`. This applies to default methods, and to effects that hold on to the service across an
///   `.await`.
///
/// Nothing has to be `'static`, and the service itself does not have to be `Send`. Two kinds of
/// default `async fn` are exceptions:
///
/// - One that takes `self` by value, or in a pointer such as `Arc<Self>`. Its future owns the
///   service, so the macro adds `Self: Send` to the method.
/// - One that uses `&mut self` or `Pin<&mut Self>`, even only to read. Whoever holds a mutable
///   reference can move the service out of it, so the future is `Send` only if the service is. Add
///   `Self: Send` to the method yourself. The macro cannot see whether the body captures the
///   receiver, and a method that does not use it needs no bound.
///
/// ```
/// use efekt::service;
///
/// #[service(send)]
/// trait Counter {
///     fn value(&self) -> u64;
///
///     fn set(&mut self, value: u64);
///
///     async fn is_zero(&self) -> bool {
///         self.value() == 0
///     }
///
///     async fn reset(&mut self)
///     where
///         Self: Send,
///     {
///         self.set(0);
///     }
/// }
/// ```
///
/// Prefer a bound on the method to `trait Counter: Send`. A service that is `Sync` but not `Send` can
/// then implement the trait and use its other methods.
///
/// # Supported traits
///
/// Visibility, documentation, attributes, supertraits, `where` clauses, associated types and
/// constants, generic methods and default methods are kept. The trait itself cannot be generic. Use
/// associated types instead.
///
/// # Renamed dependency
///
/// The generated code refers to `::efekt`. If `Cargo.toml` gives this crate another name, such as
/// `fx`, add `extern crate fx as efekt;` to the crate root.
pub use efekt_macros::service;
