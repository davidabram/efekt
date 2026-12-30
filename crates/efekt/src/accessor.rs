//! Keeps two services from providing their operations under the same name.
//!
//! The environment of a graded function consists of one wrapper for each service, which provides the
//! accessor of the service and dereferences to the next wrapper. Rust would silently choose the first
//! of two accessors with the same name. So an accessor requires that no other service has one with
//! its name. The compiler compares the names, which are types, where the accessor is called.

use crate::Tracked;
use crate::grade::count::{Compare, Greater, Less, Ordering};

/// The key of a service whose accessor has a name.
pub trait Named {
    /// The numbers of the characters, as a list.
    type Name;
}

/// The part of an environment that follows the service with the key `K`.
///
/// It provides no other accessor with the name of that service.
pub trait Without<K> {}

impl<K> Without<K> for () {}

impl<R, K> Without<K> for Tracked<'_, R> {}

/// The key of a service whose accessor has another name than that of the service with the key `K`.
pub trait DiffersFrom<K> {}

impl<J, K> DiffersFrom<K> for J
where
    J: Named,
    K: Named,
    J::Name: Compare<K::Name>,
    Ordering<J::Name, K::Name>: Distinguishes<K, J>,
{
}

/// How the names of two accessors compare.
#[diagnostic::on_unimplemented(
    message = "ambiguous service accessor: the services with the keys `{J}` and `{K}` have \
               accessors with the same name",
    label = "both services provide this accessor",
    note = "choose another name with `#[service(accessor = \"...\")]`, or require the services in \
            separate functions"
)]
pub trait Distinguishes<J, K> {}

#[diagnostic::do_not_recommend]
impl<J, K> Distinguishes<J, K> for Less {}

#[diagnostic::do_not_recommend]
impl<J, K> Distinguishes<J, K> for Greater {}
