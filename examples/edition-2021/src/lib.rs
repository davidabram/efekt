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

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use efekt::service;
    use pollster::block_on;

    use super::Measure;

    impl Measure for () {}

    thread_local! {
        static DROPPED: RefCell<Vec<&'static str>> = const { RefCell::new(Vec::new()) };
    }

    struct Guard(&'static str);

    impl Guard {
        fn temporary(&self) -> Guard {
            Guard("temporary")
        }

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
                    argument.temporary().len()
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
        assert_eq!(block_on(Native::length(&(), Guard("argument"))), 9);
        let native = DROPPED.with(RefCell::take);
        assert_eq!(block_on(Generated::length(&(), Guard("argument"))), 9);
        let generated = DROPPED.with(RefCell::take);

        assert_eq!(native, ["local", "temporary", "argument"]);
        assert_eq!(generated, native);
    }

    #[test]
    fn a_service_can_be_declared_and_used() {
        assert_eq!(block_on(Measure::length(&(), String::from(" text "))), 4);
    }
}
