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
//! A service is an ordinary trait, declared with [`#[service]`](macro@service).
//! [`#[effect]`](macro@effect) turns an `async fn` into a function that returns an effect, and
//! `#[requires]` states the services that it needs. [`#[derive(Environment)]`](macro@Environment)
//! turns a struct into an environment that provides them:
//!
//! ```
//! use efekt::{Environment, effect, service};
//!
//! #[service]
//! trait Clock {
//!     async fn now(&self) -> u64;
//! }
//!
//! #[effect]
//! #[requires(Clock)]
//! async fn now() -> Result<u64, String> {
//!     Ok(env.clock().now().await)
//! }
//!
//! #[effect]
//! #[requires(Clock)]
//! async fn elapsed(start: u64) -> Result<u64, String> {
//!     let now = now().await?;
//!     now.checked_sub(start).ok_or_else(|| format!("{start} is after {now}"))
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
//! assert_eq!(pollster::block_on(elapsed(3).run_with(&app)), Ok(4));
//! assert_eq!(pollster::block_on(elapsed(3).provide(app).run()), Ok(4));
//! ```
//!
//! The same functions can be written without macros. `now` is then
//! `fn now<R: HasClock>() -> Effect<impl Computation<R, Output = u64, Error = String>>` and builds its
//! effect with [`Effect::from_env`]. `R` stays generic, so composing effects requires every bound of
//! every part.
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
//! # Contracts
//!
//! `#[requires]` states which services a function uses. `#[effects]` states how often it does what
//! they are for. The effects are types that you define, `#[emits]` says which method has which effect,
//! and the compiler checks every contract, also through functions of other crates:
//!
//! ```
//! use efekt::{effect, service};
//!
//! pub struct Read;
//!
//! #[service]
//! pub trait Database {
//!     #[emits(Read)]
//!     async fn find_user(&self, id: u64) -> Result<String, String>;
//! }
//!
//! #[effect]
//! #[requires(Database)]
//! #[effects(Read = exactly(1))]
//! pub async fn load_user(id: u64) -> Result<String, String> {
//!     env.database().find_user(id).await
//! }
//!
//! #[effect]
//! #[requires(Database)]
//! #[effects(Read = at_most(2))]
//! pub async fn load_pair(first: u64, second: u64) -> Result<(String, String), String> {
//!     Ok((load_user(first).await?, load_user(second).await?))
//! }
//! ```
//!
//! With `at_most(1)`, `load_pair` would not compile. [`#[effect]`](macro@effect#effects) describes
//! what a contract guarantees, and [`mod@grade`] how the compiler checks it.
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

mod accessor;
mod computation;
mod effect;
mod environment;
pub mod grade;
mod operation;
mod outcome;
mod perform;
mod stored;
mod tracked;

pub use computation::{Computation, Planned};
pub use effect::Effect;
pub use environment::{Provides, Service};
pub use operation::{Operation, untracked};
pub use tracked::{ServiceWithoutEmits, Tracked};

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
    pub use crate::accessor::{DiffersFrom, Named, Without};
    pub use crate::computation::Checked;
    pub use crate::effect::{depending, graded, suspended};
    pub use crate::grade::adapters::{Fallback, Trusted, Untrusted, adapted, limited};
    pub use crate::grade::arguments::{
        Exact, Length, Unmeasured, applied, called, constant, fact, known, part,
    };
    pub use crate::grade::collections::{SliceMethods, is_collection};
    pub use crate::grade::constants::{
        Adapted, Any, Choosing, Digits, Every, Range, Skipping, Taking, decimal, declared,
        selected, selection,
    };
    pub use crate::grade::count::{Product, Sum};
    pub use crate::grade::flow::{
        Contained, DeclaredBeforeMacro, Slot, after, arrive, assume, begin, can_end, either,
        impossible, leave, link, never, plus, restated, same_function, same_variable, skipped,
        spend, unreachable, within_budget,
    };
    pub use crate::grade::iteration::{
        Again, Counted, Elements, Never, Nonempty, Partly, UNKNOWN, after_each, counted, digit,
        fresh, iterated, iterations, repeat, spend_each, visited,
    };
    pub use crate::grade::outcome::{attempt, can_fail, can_succeed, outcomes};
    pub use crate::grade::pieces::{Limited, Reduced};
    pub use crate::outcome::Outcome;
    pub use crate::perform::{Perform, recorded};
    /// The macros of the standard library that the description of a function can rely on.
    ///
    /// Whoever imports them all and then uses one gets an error if the name has another meaning there.
    pub mod standard {
        pub use core::{matches, matches as __efekt_matches};
    }

    pub use crate::stored::{
        Companion, Methods, is_companion, is_inherent, is_reference, is_result, is_stored, like,
        type_of,
    };
    pub use crate::tracked::{Annotated, Method};
}

/// Turns an `async fn` that returns a [`Result`] into a function that returns an [`Effect`].
///
/// Calling the function only captures its arguments. The body runs when the effect does. It can use
/// `return`, `?`, loops and everything else that an `async fn` can:
///
/// ```
/// use std::num::ParseIntError;
///
/// use efekt::effect;
///
/// #[effect]
/// async fn sum(numbers: &[&str]) -> Result<u32, ParseIntError> {
///     let mut sum = 0;
///     for number in numbers {
///         sum += parse(number).await?;
///     }
///     Ok(sum)
/// }
///
/// #[effect]
/// async fn parse(number: &str) -> Result<u32, ParseIntError> {
///     number.parse()
/// }
///
/// assert_eq!(pollster::block_on(sum(&["20", "22"]).run()), Ok(42));
/// ```
///
/// # Requirements
///
/// `#[requires(Database, Mailer)]` below `#[effect]` states which services the function uses, itself
/// or through other effects. Each of them must be declared with [`#[service]`](macro@service). The
/// body refers to the environment as `env`:
///
/// ```
/// use efekt::{Environment, effect, service};
///
/// #[service]
/// pub trait Database {
///     async fn find_user(&self, id: u64) -> Result<String, String>;
/// }
///
/// #[service]
/// pub trait Mailer {
///     async fn send(&self, name: &str) -> Result<(), String>;
/// }
///
/// #[effect]
/// #[requires(Database)]
/// pub async fn load_user(id: u64) -> Result<String, String> {
///     env.database().find_user(id).await
/// }
///
/// #[effect]
/// #[requires(Database, Mailer)]
/// pub async fn welcome(id: u64) -> Result<(), String> {
///     let name = load_user(id).await?;
///     env.mailer().send(&name).await
/// }
/// ```
///
/// Without `Database` in its list, `welcome` would not compile, because `load_user` needs it.
/// Without a mailer, an environment cannot run `welcome`.
///
/// For a bare name, both the service and its accessor trait must be in scope, here `Database` and
/// `HasDatabase`. A path such as `domain::Database` needs no import. A service that is imported as
/// `Storage` needs its accessor trait as `HasStorage`.
///
/// # Awaiting effects
///
/// `.await` accepts effects and futures. An effect runs in the environment of the function, which is
/// borrowed and not cloned. A future is awaited as usual. The compiler decides by type.
///
/// This applies to every `.await` that belongs to the function itself. It does not apply within:
///
/// - Closures and async blocks. They have to borrow the environment explicitly, as in
///   `async { load_user(1).run_with(env).await }`.
/// - The arguments of macros, except for those of the standard macros below. Other macros receive
///   what is written, so an effect needs `run_with(env)` there.
///
/// Forgetting this is a compile error, because an [`Effect`] is not a future.
///
/// The supported macros are `assert!`, `assert_eq!`, `assert_ne!`, their `debug_` variants, `vec!`,
/// `format!`, `format_args!`, `print!`, `println!`, `eprint!`, `eprintln!`, `write!`, `writeln!`,
/// `panic!`, `todo!`, `unimplemented!`, `unreachable!` and `matches!`, also with a path such as
/// `std::vec!` or `::core::assert!`. They evaluate their arguments as usual, so the message of an
/// assertion that holds runs no effect.
///
/// `#[effect]` recognizes these macros by name, because it cannot see where a name comes from. A
/// macro that is imported as `std::vec as list` counts as another macro. One that has the name of a
/// standard macro counts as that one if its arguments look the same.
///
/// Other macros work as usual, and can contain `return` and `?`. They only make the future of the
/// function a few bytes larger.
///
/// # Effects
///
/// `#[effects(...)]` below `#[effect]` is a contract. It lists every effect that the function can
/// have, and how often each of them occurs:
///
/// ```
/// use efekt::{effect, service};
///
/// pub struct Read;
/// pub struct Write;
///
/// #[service]
/// pub trait Database {
///     #[emits(Read)]
///     async fn find_user(&self, id: u64) -> Result<String, String>;
///
///     #[emits(Write)]
///     async fn save_user(&self, name: &str) -> Result<(), String>;
/// }
///
/// #[effect]
/// #[requires(Database)]
/// #[effects(Read = exactly(1), Write = at_most(1))]
/// pub async fn trim_name(id: u64) -> Result<(), String> {
///     let name = env.database().find_user(id).await?;
///     if name.trim() != name {
///         env.database().save_user(name.trim()).await?;
///     }
///     Ok(())
/// }
/// ```
///
/// An effect is any type, by any path. Two paths to the same type are the same effect, and two types
/// with the same name are different ones. [`#[service]`](macro@service#effects) describes how methods
/// declare their effects.
///
/// | Bound | Whenever the function returns | At any time |
/// |---|---|---|
/// | `exactly(N)` | `N` occurrences | At most `N` |
/// | `at_most(N)` | | At most `N` |
/// | `at_least(N)` | `N` or more | |
/// | `between(M, N)` | `M` or more | At most `N` |
/// | `unlimited` | | |
///
/// `M` and `N` are integer literals, or depend on the [lengths of slices](#lengths). `#[effects()]` allows
/// no effects.
///
/// ## Successes and errors
///
/// `on_ok(...)` and `on_err(...)` state what occurs if the function returns `Ok`, and what if it returns
/// `Err`:
///
/// ```
/// use efekt::{effect, service};
///
/// pub struct Read;
/// pub struct Log;
///
/// #[service]
/// pub trait Database {
///     #[emits(Read)]
///     async fn find_user(&self, id: u64) -> Result<u64, String>;
///
///     #[emits(Log)]
///     async fn log(&self, text: &str);
/// }
///
/// #[effect]
/// #[requires(Database)]
/// #[effects(on_ok(Read = exactly(4)), on_err(Read = between(1, 4)))]
/// pub async fn load_batch(first: u64) -> Result<Vec<u64>, String> {
///     let mut users = Vec::new();
///     for offset in 0..4 {
///         users.push(env.database().find_user(first + offset).await?);
///     }
///     Ok(users)
/// }
///
/// #[effect]
/// #[requires(Database)]
/// #[effects(on_ok(Read = exactly(4)), on_err(Read = between(1, 4), Log = exactly(1)))]
/// pub async fn load_and_log() -> Result<Vec<u64>, String> {
///     match load_batch(0).await {
///         Ok(users) => Ok(users),
///         Err(error) => {
///             env.database().log(&error).await;
///             Err(error)
///         }
///     }
/// }
/// ```
///
/// Both groups are required, and `on_err()` allows no effects. An effect that only one of them
/// lists must not occur with the other outcome. A bound outside of the groups applies to both. Until
/// the function returns, nobody knows the outcome, so the upper limit is the greater one of both.
///
/// After `load_batch(0).await?`, the compiler continues with what `on_ok` says. It also distinguishes
/// the outcomes of `.await` in a `match`, `if let`, `let ... else` and `while let`, and those of the
/// results that a function returns: `Ok(...)`, `Err(...)`, an `.await`, and blocks, `if` and `match`
/// that end with them. `map`, `map_err`, `inspect` and `inspect_err` keep the outcome if their
/// argument is a closure or a path.
///
/// **Everything else can be a success or an error**, such as a result in a variable. Then both groups
/// have to hold. `Ok(result?)` instead of `result` tells them apart.
///
/// ## What counts
///
/// - An effect occurs when execution reaches the `.await` of the operation, **even if the operation
///   fails**. Creating or dropping an operation is no occurrence.
/// - Returning an error is a normal way to return. A `?` can end the function after one of two
///   operations, so `exactly(2)` does not hold for them, but `between(1, 2)` does. The compiler only
///   sees types: a `?` can end the function even if the error never happens.
/// - A panic, an endless loop, and dropping the future before it completes are not normal ways to
///   return. The upper limits hold then too, but the lower ones do not.
/// - An operation in a `for` occurs as often as the loop runs, if the code states the number: as a
///   range of literals or constants such as `0..4`, `1..=RETRIES` and `0..2 * limits::BATCH`, or as an
///   array such as `[1, 2, 3]`. `break`, `continue`, `return` and `?` can end the loop or an iteration
///   early, which lowers the least number.
/// - `take` with a literal or a constant limits every iterator of the standard library:
///   `for id in ids.iter().take(10)` has at most 10 iterations.
/// - A number can depend on the length of a slice, as in `exactly(ids.len())`. `min` and `saturating_sub` limit it:
///   `exactly(ids.len().saturating_sub(OFFSET).min(PAGE_SIZE))` is what a loop over
///   `ids.iter().skip(OFFSET).take(PAGE_SIZE)` does. The compiler evaluates the constants.
/// - Any other loop can have any number of iterations. An operation in it has no upper limit, unless
///   the loop ends right after it.
///
/// ```
/// # use efekt::{effect, service};
/// # pub struct Read;
/// # #[service]
/// # pub trait Database { #[emits(Read)] async fn find_user(&self, id: u64) -> Result<u64, String>; }
/// #[effect]
/// #[requires(Database)]
/// #[effects(Read = exactly(12))]
/// async fn load_matrix() -> Result<u64, String> {
///     let mut sum = 0;
///     for row in 0..3 {
///         for column in 0..4 {
///             sum += env.database().find_user(row * 4 + column).await.unwrap_or(0);
///         }
///     }
///     Ok(sum)
/// }
/// ```
///
/// ## Lengths
///
/// If a parameter is written as `name: &[T]`, a number can contain `name.len()`. Numbers can be added, and
/// multiplied with a literal. The same is true for `[T; N]` and `&[T; N]`, and with the feature `alloc` for
/// `Vec<T>` and `&Vec<T>`. The contract holds for every length, including 0:
///
/// ```
/// # use efekt::{effect, service};
/// # pub struct Read;
/// # #[service]
/// # pub trait Database { #[emits(Read)] async fn find_user(&self, id: u64) -> Result<u64, String>; }
/// #[effect]
/// #[requires(Database)]
/// #[effects(on_ok(Read = exactly(ids.len())), on_err(Read = at_most(ids.len())))]
/// async fn load_all(ids: &[u64]) -> Result<u64, String> {
///     let mut sum = 0;
///     for id in ids {
///         sum += env.database().find_user(*id).await?;
///     }
///     Ok(sum)
/// }
///
/// #[effect]
/// #[requires(Database)]
/// #[effects(Read = at_most(admins.len() * 2 + guests.len()))]
/// async fn load_groups(admins: &[u64], guests: &[u64]) -> Result<u64, String> {
///     Ok(load_all(admins).await? + load_all(guests).await? + load_all(admins).await?)
/// }
/// ```
///
/// In such a function, `for id in ids`, `for id in ids.iter()` and `for index in 0..ids.len()` run
/// `ids.len()` times. A caller replaces the lengths by those of its own parameters, or of parts such as
/// `&ids[1..]`, if it calls and awaits the function directly. For all other arguments, and for combinators, the
/// effects can occur any number of times. The same is true for a loop over a slice within another one.
///
/// The contract also takes into account what the function finds out about these lengths:
///
/// ```
/// # use efekt::{effect, service};
/// # pub struct Read;
/// # #[service]
/// # pub trait Database { #[emits(Read)] async fn find_user(&self, id: u64) -> Result<u64, String>; }
/// #[effect]
/// #[requires(Database)]
/// #[effects(Read = exactly(ids.len()))]
/// async fn count_users(ids: &[u64]) -> Result<u64, String> {
///     let Some((first, others)) = ids.split_first() else {
///         return Ok(0);
///     };
///     let mut count = u64::from(env.database().find_user(*first).await.is_ok());
///     for id in others {
///         count += u64::from(env.database().find_user(*id).await.is_ok());
///     }
///     Ok(count)
/// }
/// ```
///
/// This includes `is_empty`, comparisons of `len` with a literal, `first`, `last`, `get`, `split_first`,
/// `split_last` and `split_at`, positions and parts whose limits are literals, and that a loop over a slice only
/// runs if there is an element.
///
/// The results can be in variables without `mut`, as in `let count = ids.len();` and `let is_empty = count == 0;`.
/// Patterns for a slice or its length divide the lengths, and so do `take`, `skip`, `enumerate` and `rev` of a
/// slice:
///
/// ```
/// # use efekt::{effect, service};
/// # pub struct Read;
/// # #[service]
/// # pub trait Database { #[emits(Read)] async fn find_user(&self, id: u64) -> Result<u64, String>; }
/// #[effect]
/// #[requires(Database)]
/// #[effects(Read = exactly(ids.len()))]
/// async fn count_users(ids: &[u64]) -> Result<u64, String> {
///     let [first, others @ ..] = ids else {
///         return Ok(0);
///     };
///     let mut count = u64::from(env.database().find_user(*first).await.is_ok());
///     for id in others.iter().take(10) {
///         count += u64::from(env.database().find_user(*id).await.is_ok());
///     }
///     for id in others.iter().skip(10) {
///         count += u64::from(env.database().find_user(*id).await.is_ok());
///     }
///     Ok(count)
/// }
/// ```
///
/// Only the function with this contract tells which of its arguments it is about. A function without
/// `#[effect]` that returns its effect can have passed on other slices, so it cannot be called in this way.
///
/// ## What can be awaited
///
/// Every operation needs a known grade. These have one:
///
/// - Methods of services with `#[emits]`.
/// - Functions with `#[effects]`, and effects whose signature states a
///   [`Grade`](Planned::Grade).
/// - Combinations of such effects, for example with `map` or `and_then`.
/// - A future in [`untracked`], which states that the future has no tracked effects.
///
/// Everything else is an error, including effects without a contract and ordinary futures. **A
/// function without `#[effects]` has an unknown grade.** That is not the same as no effects, and no
/// contract accepts it, not even `unlimited`.
///
/// ## The environment
///
/// `env` provides the services, but it is not an environment itself. `env.database()` returns an
/// object with the methods of the service, which return an [`Operation`]. Only an `.await` of the
/// function itself performs it. Therefore `load_user(id).run_with(env)`, a function that expects the
/// environment or the service, and `env` in an async block do not compile.
///
/// An effect that is an argument runs with [`env.provide_to(effect)`](Tracked::provide_to), if the
/// function names its environment.
///
/// ## Unsupported code
///
/// - `.await` in the arguments of a macro or in a match guard. Bind the result to a variable before.
/// - `return` and `?` in the arguments of a standard macro.
/// - A macro that expands to a `return`, `?` or `break`, such as `bail!`, or that declares variables
///   for the code after it. Each macro is evaluated in a closure, so it cannot leave the function
///   unnoticed.
/// - More than three compound assignments such as `a[x.await?] += y.await?` within each other. The
///   types decide which side is evaluated first, so the contract has to hold for both orders.
/// - A function that calls itself. It needs a `Box`, which hides the grade.
/// - Calling an accessor whose name two services of the function share. Each of them can be used in a
///   function of its own.
///
/// All of this works in functions without `#[effects]`.
///
/// ## Messages
///
/// Numbers appear as types that begin with the last digit: `Times<2>` is 2, and `Times<2, Times<1>>`
/// is 12.
///
/// ```text
/// error[E0277]: effect budget exceeded: `Read` is declared as `AtMost<Times<1>>`, but may occur `Times<2>`
///    |     let second = load_user(second).await?;
///    |                  ^^^^^^^^^^^^^^^^^^----- exceeds the budget for `Read`
/// ```
///
/// | Message | Meaning |
/// |---|---|
/// | effect budget exceeded | This operation can be one too many. |
/// | effect count mismatch | The function can return here, before the effect has occurred often enough. |
/// | ... on success, ... on error | The same for `on_ok` or `on_err`. |
/// | is not the variant of `core::result::Result` | Something else has the name `Ok` or `Err`. |
/// | undeclared effect | The contract does not list this effect. |
/// | ambiguous service accessor | Two required services have accessors with this name. |
/// | cannot establish the effect count | Nothing is known about this operation. |
/// | type annotations needed | The contract lists the same type twice, for example through an alias. |
///
/// All of these are errors of the type checker. `cargo check` reports them, also in generic functions
/// that nobody calls.
///
/// ## What a contract does not say
///
/// A contract is about the effects that services declare. **Nothing checks `#[emits]`,
/// [`untracked`] or [`Effect::assume_grade`].** A contract is as true as those that it depends on. It
/// also does not cover code that uses other means than `env` and `.await`: a closure can write a file,
/// and a synchronous call can block on an effect in some other environment.
///
/// # The environment
///
/// `#[effect(env = "ctx")]` gives the environment another name, for example because a parameter is
/// called `env`.
///
/// `#[effect(env = "env: R")]` also names its type, which must be a type parameter of the function.
/// An effect that is passed as an argument needs this, since it has to run in the same environment.
/// `R: Copy` allows that for borrowed environments, and `R: Clone` with `env.clone()` also for an
/// `Arc`:
///
/// ```
/// use efekt::{Computation, Effect, effect};
///
/// #[effect(env = "env: R")]
/// async fn both<R: Copy, A, E>(
///     first: Effect<impl Computation<R, Output = A, Error = E>>,
///     second: Effect<impl Computation<R, Output = A, Error = E>>,
/// ) -> Result<[A; 2], E> {
///     Ok([first.run_with(*env).await?, second.run_with(*env).await?])
/// }
///
/// let program = both(Effect::succeed(1), Effect::succeed(2));
/// assert_eq!(pollster::block_on(program.run()), Ok::<_, String>([1, 2]));
/// ```
///
/// A function that calls itself needs the same, and a `Box` as in any recursive `async fn`:
///
/// ```
/// use std::pin::Pin;
///
/// use efekt::effect;
///
/// #[effect(env = "env: R")]
/// async fn factorial<R: Copy>(number: u64) -> Result<u64, String> {
///     if number == 0 {
///         return Ok(1);
///     }
///     let rest: Pin<Box<dyn Future<Output = _>>> = Box::pin(factorial(number - 1).run_with(*env));
///     number.checked_mul(rest.await?).ok_or_else(|| "overflow".to_owned())
/// }
///
/// assert_eq!(pollster::block_on(factorial(5).run()), Ok(120));
/// ```
///
/// # Supported functions
///
/// Visibility, documentation, attributes, generic parameters, `where` clauses, borrowed arguments,
/// patterns and `impl Trait` are kept. Arguments are dropped as in the `async fn`. The environment
/// becomes the last type parameter, so explicit type arguments need an additional `_`.
///
/// The return type is a [`Result`], by any path, or an alias of one such as `std::io::Result<A>`.
/// An alias that is itself called `Result` and has two parameters must list the output first.
///
/// These are not supported:
///
/// - Methods with a receiver, `const` and `extern` functions, and functions that are not `async`.
/// - Outputs that borrow from the environment. They can borrow from the arguments.
/// - `#[requires]` above `#[effect]`.
///
/// `#[cfg_attr(feature = "audit", requires(Audit))]` states a conditional requirement.
///
/// Names that begin with `__efekt` are reserved for the generated code. It uses no other names that
/// a constant, a static or a unit struct could collide with, except for the environment.
///
/// # `Send`
///
/// The macro neither requires nor promises [`Send`]. The compiler infers it as [`Effect`] describes.
///
/// # Renamed dependency
///
/// The generated code refers to `::efekt`. If `Cargo.toml` gives this crate another name, such as
/// `fx`, add `extern crate fx as efekt;` to the crate root.
pub use efekt_macros::effect;

/// States how often effects occur, as a type.
///
/// It accepts what [`#[effects]`](macro@effect#effects) accepts. The result is the
/// [`Grade`](Planned::Grade) of a function that is not written with [`#[effect]`](macro@effect), or
/// of an effect that a function receives:
///
/// ```
/// use efekt::{Computation, Effect, effect, grade, service};
///
/// pub struct Read;
///
/// #[service]
/// pub trait Cache {
///     #[emits(Read)]
///     async fn find(&self, key: &str) -> Result<u64, String>;
/// }
///
/// type ReadOnce = grade!(Read = exactly(1));
/// type ReadTwice = grade!(Read = between(1, 2));
///
/// #[effect]
/// #[requires(Cache)]
/// #[effects(Read = exactly(1))]
/// pub async fn find(key: &str) -> Result<u64, String> {
///     env.cache().find(key).await
/// }
///
/// pub fn find_either<R: HasCache>(
///     first: &str,
///     second: &str,
/// ) -> Effect<impl Computation<R, Output = u64, Error = String, Grade = ReadTwice>> {
///     find(first).or_else(|_| find(second)).check_grade()
/// }
///
/// #[effect(env = "env: R")]
/// #[effects(Read = exactly(1))]
/// pub async fn or_zero<R: Clone>(
///     load: Effect<impl Computation<R, Output = u64, Error = String, Grade = ReadOnce>>,
/// ) -> Result<u64, String> {
///     Ok(env.provide_to(load).await.unwrap_or(0))
/// }
/// ```
///
/// [`check_grade`](Effect::check_grade) compares a grade with a contract. A signature with another
/// grade than that of the effect does not compile.
///
/// `on_ok` and `on_err` work as well. This effect tries again after an error:
///
/// ```
/// # use efekt::{Computation, Effect, effect, grade, service};
/// # pub struct Read;
/// # #[service]
/// # pub trait Cache { #[emits(Read)] async fn find(&self, key: &str) -> Result<u64, String>; }
/// # #[effect]
/// # #[requires(Cache)]
/// # #[effects(Read = exactly(1))]
/// # pub async fn find(key: &str) -> Result<u64, String> { env.cache().find(key).await }
/// type UpToTwice = grade!(on_ok(Read = between(1, 2)), on_err(Read = exactly(2)));
///
/// pub fn find_again<R: HasCache>(
///     key: &str,
/// ) -> Effect<impl Computation<R, Output = u64, Error = String, Grade = UpToTwice>> {
///     find(key).or_else(move |_| find(key)).check_grade()
/// }
/// ```
pub use efekt_macros::grade;

/// Declares a service, which environments provide and effects require.
///
/// The trait stays an ordinary trait. For `Database`, the macro adds:
///
/// - `HasDatabase`, an accessor trait with the associated type `Database` and the method
///   `database()`. Every environment that provides the service implements it, and so do references to
///   that environment.
/// - `DatabaseKey`, a type that identifies the service in [`Provides`].
///
/// Functions with [`#[effect]`](macro@effect) name the service itself. Without that macro, an effect
/// names the accessor trait as a bound:
///
/// ```
/// use efekt::{Computation, Effect, effect, service};
///
/// #[service]
/// pub trait Database {
///     async fn find_user(&self, id: u64) -> Result<String, String>;
/// }
///
/// #[effect]
/// #[requires(Database)]
/// pub async fn find_user(id: u64) -> Result<String, String> {
///     env.database().find_user(id).await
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
/// use efekt::{effect, service};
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
/// #[effect]
/// #[requires(Clock)]
/// async fn now() -> Result<u64, String> {
///     Ok(env.clock().now().await)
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
/// # Effects
///
/// `#[emits(...)]` states which effects a method has. An effect is any type of your own, with or
/// without a value. Functions with [`#[effects]`](macro@effect#effects) build on it:
///
/// ```
/// use efekt::service;
///
/// pub struct Read;
/// pub struct Email;
/// pub struct Network;
///
/// #[service]
/// pub trait Mailer {
///     #[emits(Email, Network)]
///     async fn send(&self, message: &str) -> Result<(), String>;
///
///     #[emits(Email = at_most(10), Network = 2)]
///     async fn send_all(&self, messages: &[&str]) -> Result<(), String>;
///
///     #[emits()]
///     fn sender(&self) -> &str;
///
///     async fn log_in(&self) -> Result<(), String>;
/// }
/// ```
///
/// Each effect occurs once for every call that is awaited, whether it succeeds or not. `Network = 2`
/// means twice, and the bounds of `#[effects]` work as well.
///
/// `#[emits()]` states that a method has no effects. A method without the attribute, such as
/// `log_in`, has unknown effects: functions with `#[effects]` cannot use it, and others can.
///
/// **Nothing checks these statements.** They are where counting begins, so every implementation of
/// the service has to respect them, and so do default methods. In particular, a method that returns a
/// future must not do anything before the future is polled.
///
/// A method with effects takes `&self`, and is an `async fn` or returns a future. The attribute
/// cannot be in a `#[cfg_attr]`. The trait stays the same with and without it.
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
