//! Declares every supported form of a service without causing a warning.

#![deny(warnings, missing_docs, unreachable_pub)]

use std::fmt::Debug;

use efekt::{Environment, service};
use pollster::block_on;

/// A service in a nested module, with everything that a trait can contain.
pub mod nested {
    use super::*;

    /// Keeps values.
    #[service]
    #[must_use = "a store does nothing by itself"]
    pub trait Store: Debug {
        /// The kind of value.
        type Value: PartialEq + Debug;

        /// How many values fit.
        const CAPACITY: usize = 1;

        /// Creates an empty store.
        fn empty() -> Self
        where
            Self: Sized;

        /// Returns the value.
        #[must_use]
        fn get(&self) -> Option<&Self::Value>;

        /// Waits for the value.
        async fn wait(&self) -> &Self::Value;

        /// Returns whether there is a value.
        fn is_full(&self) -> bool {
            self.get().is_some()
        }

        /// Waits for the value and compares it.
        async fn matches<T: PartialEq<Self::Value>>(&self, expected: T) -> bool {
            expected == *self.wait().await
        }
    }
}

#[service(accessor = "log")]
pub(crate) trait Journal {
    fn entries(&self) -> usize;
}

#[service]
trait Private {
    fn secret(&self) -> u32;
}

#[service]
#[cfg(any())]
trait Disabled {
    fn missing(&self) -> DoesNotExist;
}

#[derive(Debug)]
struct Constant;

impl nested::Store for Constant {
    type Value = u32;

    fn empty() -> Self {
        Self
    }

    fn get(&self) -> Option<&u32> {
        Some(&7)
    }

    async fn wait(&self) -> &u32 {
        &7
    }
}

impl Journal for Constant {
    fn entries(&self) -> usize {
        3
    }
}

impl Private for Constant {
    fn secret(&self) -> u32 {
        42
    }
}

#[derive(Environment)]
struct App {
    #[provides(nested::Store)]
    store: Constant,
    #[provides(Journal, Private)]
    others: Constant,
}

fn read<R: nested::HasStore<Store: nested::Store<Value = u32>> + HasJournal + HasPrivate>(
    env: &R,
) -> (bool, usize, u32) {
    use nested::Store;

    let full = env.store().is_full() && block_on(env.store().matches(7));
    (full, env.log().entries(), env.private().secret())
}

fn main() {
    use nested::Store;

    let app = App {
        store: Constant::empty(),
        others: Constant,
    };
    assert_eq!(read(&app), (true, 3, 42));
    assert_eq!(Constant::CAPACITY, 1);
}
