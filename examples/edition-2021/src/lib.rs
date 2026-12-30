//! Declares a service in the 2021 edition.
//!
//! The edition decides when the temporaries of the last expression in a block are dropped. The
//! default methods of a service follow the edition of the crate that declares it.

use efekt::service;

/// Measures text.
#[service(send)]
pub trait Measure {
    /// Returns the length of the text without the surrounding whitespace.
    async fn length(&self, text: String) -> usize {
        text.trim().len()
    }
}

/// Tells the time.
#[rustfmt::skip]
#[deny(warnings)]
#[service(send)]
pub trait Clock {
    /// Returns the current time.
    async fn now(&self) -> u64 { 42 }

    /// Returns the time after a delay.
    async fn after(&self, delay: u64) -> u64 { self.now().await + delay }

    /// Stops the clock and returns the last time.
    async fn stop(self) -> u64 where Self: Sized { 42 }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use efekt::service;
    use pollster::block_on;

    use super::{Clock, Measure};

    impl Measure for () {}

    impl Clock for () {}

    thread_local! {
        static DROPPED: RefCell<Vec<&'static str>> = const { RefCell::new(Vec::new()) };
    }

    struct Guard(&'static str);

    impl Guard {
        fn len(&self) -> usize {
            self.0.len()
        }
    }

    impl Drop for Guard {
        fn drop(&mut self) {
            DROPPED.with(|dropped| dropped.borrow_mut().push(self.0));
        }
    }

    macro_rules! declare {
        ($(#[$attribute:meta])* $service:ident) => {
            $(#[$attribute])*
            trait $service {
                async fn length(&self, argument: Guard) -> usize {
                    let _local = Guard("local");
                    argument.len() + Guard("temporary").len()
                }

                #[allow(clippy::needless_return)]
                async fn returned(&self, argument: Guard) -> usize {
                    let _local = Guard("local");
                    return argument.len() + Guard("temporary").len();
                }

                #[allow(clippy::needless_return)]
                #[rustfmt::skip]
                async fn returned_last(&self, argument: Guard) -> usize {
                    let _local = Guard("local");
                    return argument.len() + Guard("temporary").len()
                }
            }

            impl $service for () {}
        };
    }

    declare!(
        #[service(send)]
        Generated
    );
    declare!(
        #[allow(async_fn_in_trait)]
        Native
    );

    #[test]
    fn temporaries_of_the_last_expression_outlive_the_local_variables() {
        assert_eq!(block_on(Native::length(&(), Guard("argument"))), 17);
        let native = DROPPED.with(RefCell::take);
        assert_eq!(block_on(Generated::length(&(), Guard("argument"))), 17);
        let generated = DROPPED.with(RefCell::take);

        assert_eq!(native, ["local", "temporary", "argument"]);
        assert_eq!(generated, native);
    }

    #[test]
    fn temporaries_of_returned_expressions_are_dropped_like_in_an_async_fn() {
        macro_rules! observe {
            ($service:ident, $method:ident) => {{
                assert_eq!(block_on($service::$method(&(), Guard("argument"))), 17);
                DROPPED.with(RefCell::take)
            }};
        }

        let native = observe!(Native, returned);
        assert_eq!(native, ["temporary", "local", "argument"]);
        assert_eq!(observe!(Generated, returned), native);

        let native = observe!(Native, returned_last);
        assert_eq!(native, ["local", "temporary", "argument"]);
        assert_eq!(observe!(Generated, returned_last), native);
    }

    #[test]
    fn a_service_can_be_declared_and_used() {
        assert_eq!(block_on(Measure::length(&(), String::from(" text "))), 4);
        assert_eq!(block_on(().after(1)), 43);
        assert_eq!(block_on(().stop()), 42);
    }
}
