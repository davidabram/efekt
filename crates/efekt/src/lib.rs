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
//! A service is an ordinary trait. An accessor trait says that an environment supplies it, and a
//! bound on `R` says that an effect needs it. `R` stays generic, so composing effects requires every
//! bound of every part:
//!
//! ```
//! use efekt::{Computation, Effect};
//!
//! trait Clock {
//!     async fn now(&self) -> u64;
//! }
//!
//! trait HasClock {
//!     type Clock: Clock;
//!
//!     fn clock(&self) -> &Self::Clock;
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
//! impl HasClock for FixedClock {
//!     type Clock = Self;
//!
//!     fn clock(&self) -> &Self {
//!         self
//!     }
//! }
//!
//! assert_eq!(pollster::block_on(now().provide(FixedClock(7)).run()), Ok(7));
//! ```
//!
//! [`Effect::run`] supplies `()`, which implements no accessor trait, so running an effect with an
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
//! The crate is `no_std` and does not link `alloc`, so it cannot allocate.

#![no_std]

#[cfg(test)]
extern crate std;

mod computation;
mod effect;

pub use computation::Computation;
pub use effect::Effect;

#[doc(hidden)]
pub use efekt_macros;
