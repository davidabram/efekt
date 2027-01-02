//! Property-based and differential tests of `efekt`, driven by [Hegel](https://hegel.dev).
//!
//! [`Program`] describes an effectful program. [`interpreter`] says what it does, without any code of
//! `efekt`. [`render`] turns it into Rust, and [`compiler`] compiles and runs that.
//!
//! `docs/property-testing.md` in the repository explains how to run and extend the tests.

pub mod algebra;
pub mod compiler;
pub mod contract;
pub mod interpreter;
pub mod precision;
pub mod profile;
pub mod program;
pub mod render;
pub mod search;
pub mod slices;
pub mod subject;
pub mod unroll;
pub mod windows;

pub use program::Program;
