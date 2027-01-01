//! The effects that this example distinguishes.
//!
//! A label is an ordinary type. It needs no trait and no value, and this crate does not depend on
//! efekt.

use std::marker::PhantomData;

/// Reads from the database.
pub struct Read;

/// Changes the database.
pub struct Write;

/// Sends an email.
pub struct Email;

/// Talks to another machine.
pub struct Network;

/// Extends the session that has been borrowed for `'a`. Two sessions are two effects.
pub struct Extend<'a>(PhantomData<fn(&'a ()) -> &'a ()>);

/// Another name for the same effect.
pub type Query = Read;

/// Effects on the audit log.
pub mod audit {
    /// Reads from the audit log. This is not [`Read`](super::Read), although it has the same name.
    pub struct Read;
}
