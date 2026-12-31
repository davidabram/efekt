//! Declares a service in the 2021 edition.
//!
//! The edition decides when the temporaries of the last expression in a block are dropped. The
//! default methods of a service follow the edition of the crate that declares it.

use std::future::Future;

use efekt::{effect, service};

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

/// Measures several texts at the same time of day.
#[effect]
#[requires(Measure, Clock)]
pub async fn measure_all(texts: &[&str]) -> Result<(usize, u64), String> {
    let mut length = 0;
    for text in texts {
        length += measure(text).await?;
    }
    Ok((length, env.clock().now().await))
}

/// Measures one text, which cannot be empty.
#[effect]
#[requires(Measure)]
pub async fn measure(text: &str) -> Result<usize, String> {
    match env.measure().length(trim(text).await?.to_owned()).await {
        0 => Err(String::from("empty")),
        length => Ok(length),
    }
}

/// Searches for text.
pub struct Search;

/// Finds words in a text.
#[service(send)]
pub trait Index {
    /// Returns the position of a word.
    #[emits(Search)]
    async fn find(&self, text: &str, word: &str) -> Option<usize> {
        text.find(word)
    }

    /// Returns the words of a text. The future borrows both arguments.
    #[emits(Search = 2)]
    fn words<'a>(&'a self, text: &'a str) -> impl Future<Output = Vec<&'a str>> + Send + 'a;
}

/// Finds two words. If the first one is missing, it does not search for the second one.
#[effect]
#[requires(Index)]
#[effects(Search = between(1, 2))]
pub async fn find_both(text: &str, first: &str, second: &str) -> Result<[usize; 2], String> {
    let first = env.index().find(text, first).await.ok_or(first)?;
    let Some(second) = env.index().find(text, second).await else {
        return Err(second.to_owned());
    };
    Ok([first, second])
}

/// Counts the words of a text.
#[effect]
#[requires(Index)]
#[effects(Search = exactly(2))]
pub async fn count_words(text: &str) -> Result<usize, String> {
    let words = env.index().words(text);
    Ok(words.await.len())
}

/// The words that [`count_known_words`] searches for.
pub const KNOWN: [&str; 3] = ["one", "two", "three"];

/// Counts how many known words a text contains.
#[effect]
#[requires(Index)]
#[effects(Search = exactly(6))]
pub async fn count_known_words(text: &str) -> Result<usize, String> {
    let mut count = 0;
    for index in 0..3 {
        count += usize::from(env.index().find(text, KNOWN[index]).await.is_some());
    }
    for word in ["one", "two", "three"] {
        if env.index().find(text, word).await.is_none() {
            continue;
        }
        count += 1;
    }
    Ok(count)
}

/// Finds each known word. It fails at the first one that is missing.
#[effect]
#[requires(Index)]
#[effects(on_ok(Search = exactly(3)), on_err(Search = between(1, 3)))]
pub async fn find_known_words(text: &str) -> Result<Vec<usize>, &'static str> {
    let mut positions = Vec::new();
    for index in 0..3 {
        let word = KNOWN[index];
        match env.index().find(text, word).await {
            Some(position) => positions.push(position),
            None => return Err(word),
        }
    }
    Ok(positions)
}

/// Finds each known word in one of two texts.
#[effect]
#[requires(Index)]
#[effects(on_ok(Search = between(3, 6)), on_err(Search = between(2, 6)))]
pub async fn find_in_either(first: &str, second: &str) -> Result<Vec<usize>, &'static str> {
    if let Ok(positions) = find_known_words(first).await {
        return Ok(positions);
    }
    find_known_words(second).await
}

/// Finds each known word in both texts, and looks at the results only when it has both.
#[effect]
#[requires(Index)]
#[effects(on_ok(Search = exactly(6)), on_err(Search = between(2, 6)))]
pub async fn find_in_both(first: &str, second: &str) -> Result<usize, &'static str> {
    let first = find_known_words(first).await;
    let second = find_known_words(second).await;
    Ok(first?.len() + second?.len())
}

/// Returns the longer text.
#[effect]
pub async fn longer(first: &str, second: &str) -> Result<usize, String> {
    if first == second {
        return Err(first.to_owned());
    }
    Ok(first.len().max(second.len()))
}

/// Removes the surrounding whitespace.
#[effect]
pub async fn trim(text: &str) -> Result<&str, String> {
    Ok(text.trim())
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use efekt::{Environment, effect, service};
    use pollster::block_on;

    use super::{
        Clock, Index, Measure, count_known_words, count_words, find_both, find_in_both,
        find_in_either, longer, measure_all, trim,
    };

    impl Measure for () {}

    impl Clock for () {}

    impl Index for () {
        async fn words<'a>(&'a self, text: &'a str) -> Vec<&'a str> {
            text.split(' ').collect()
        }
    }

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

    macro_rules! declare_function {
        ($(#[$attribute:meta])* $name:ident) => {
            $(#[$attribute])*
            async fn $name(argument: Guard) -> Result<usize, usize> {
                let _local = Guard("local");
                (argument.len() + Guard("temporary").len() > 1).then_some(17).ok_or(0)
            }
        };
    }

    declare_function!(native);
    declare_function!(
        #[effect]
        effectful
    );

    #[test]
    fn an_effectful_function_drops_temporaries_like_an_async_fn() {
        assert_eq!(block_on(native(Guard("argument"))), Ok(17));
        let native = DROPPED.with(RefCell::take);
        assert_eq!(block_on(effectful(Guard("argument")).run()), Ok(17));
        let effectful = DROPPED.with(RefCell::take);

        assert_eq!(native, ["local", "temporary", "argument"]);
        assert_eq!(effectful, native);
    }

    #[derive(Environment)]
    struct App {
        #[provides(Clock, Measure)]
        services: (),
    }

    #[test]
    fn effectful_functions_can_await_each_other() {
        let app = App { services: () };

        assert_eq!(
            block_on(measure_all(&["a", " bc "]).run_with(&app)),
            Ok((3, 42)),
        );
        assert_eq!(
            block_on(measure_all(&["a", " "]).run_with(&app)),
            Err(String::from("empty")),
        );
    }

    #[test]
    fn effectful_functions_can_borrow_their_arguments() {
        let text = String::from(" text ");
        let trimmed = {
            let longer = block_on(longer(&text, &String::from("other")).run());
            assert_eq!(longer, Ok(6));
            block_on(trim(&text).run())
        };

        assert_eq!(trimmed, Ok("text"));
    }

    #[test]
    fn a_service_can_be_declared_and_used() {
        assert_eq!(block_on(Measure::length(&(), String::from(" text "))), 4);
        assert_eq!(block_on(().after(1)), 43);
        assert_eq!(block_on(().stop()), 42);
    }

    #[test]
    fn contracts_work_in_the_2021_edition() {
        #[derive(Environment)]
        struct App {
            #[provides(Index)]
            index: (),
        }

        let app = App { index: () };
        let program = |second| find_both("one two", "one", second).run_with(&app);
        assert_eq!(block_on(program("two")), Ok([0, 4]));
        assert_eq!(block_on(program("three")), Err("three".to_owned()));
        assert_eq!(block_on(count_words("one two").run_with(&app)), Ok(2));
        assert_eq!(block_on(count_known_words("one two").run_with(&app)), Ok(4));
        let program = |first, second| find_in_either(first, second).run_with(&app);
        assert_eq!(block_on(program("one", "one two three")), Ok(vec![0, 4, 8]));
        assert_eq!(block_on(program("one", "one two")), Err("three"));
        let program = |first, second| find_in_both(first, second).run_with(&app);
        assert_eq!(block_on(program("one two three", "three two one")), Ok(6));
        assert_eq!(block_on(program("one two", "one")), Err("three"));
    }
}
