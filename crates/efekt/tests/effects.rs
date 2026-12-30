//! Runs functions with `#[effect]` and compares them with the `async fn` that they are written as.

mod common;

use std::cell::Cell;
use std::convert::Infallible;
use std::error::Error;
use std::fmt::{self, Display};
use std::future::pending;
use std::io;
use std::rc::Rc;

use common::{Guard, Log, observe};
use efekt::{Computation, Effect, effect};
use pollster::block_on;

#[derive(Debug, PartialEq)]
struct ParseError(String);

impl From<std::num::ParseIntError> for ParseError {
    fn from(error: std::num::ParseIntError) -> Self {
        Self(error.to_string())
    }
}

#[effect]
async fn answer() -> Result<u64, ParseError> {
    Ok(42)
}

#[effect]
async fn parse(text: &str) -> Result<u64, ParseError> {
    if text.is_empty() {
        return Err(ParseError("empty".to_owned()));
    }
    let number: u64 = text.trim().parse()?;
    Ok(number)
}

#[test]
fn an_effect_without_services_runs_in_any_environment() {
    assert_eq!(block_on(answer().run()), Ok(42));
    assert_eq!(block_on(answer().run_with(&"environment")), Ok(42));
    assert_eq!(block_on(answer().provide(7).run()), Ok(42));
}

#[test]
fn errors_leave_a_function_early() {
    assert_eq!(block_on(parse(" 7 ").run()), Ok(7));
    assert_eq!(
        block_on(parse("").run()),
        Err(ParseError("empty".to_owned())),
    );
    assert_eq!(
        block_on(parse("seven").run()),
        Err(ParseError("invalid digit found in string".to_owned())),
    );
}

#[test]
fn a_body_runs_once_and_only_when_it_is_polled() {
    #[effect]
    async fn count(calls: &Cell<u32>) -> Result<u32, Infallible> {
        calls.set(calls.get() + 1);
        Ok(calls.get())
    }

    let calls = Cell::new(0);
    let effect = count(&calls);
    let future = effect.provide("environment").run();
    assert_eq!(calls.get(), 0);

    assert_eq!(block_on(future), Ok(1));
    assert_eq!(calls.get(), 1);
}

#[test]
fn effects_from_functions_and_handwritten_effects_combine() {
    fn double<R>(number: u64) -> Effect<impl Computation<R, Output = u64, Error = Infallible>> {
        Effect::from_env(async move |_: &R| Ok(number * 2))
    }

    let widen = |never: Infallible| match never {};
    let effect = answer()
        .and_then(move |number| double(number).map_err(widen))
        .zip(parse("x").or_else(|error| Effect::succeed(error.0.len() as u64)))
        .map(|(double, length)| double + length);

    assert_eq!(block_on(effect.run()), Ok(84 + 29));
}

#[test]
fn an_output_can_borrow_from_the_arguments() {
    #[effect]
    async fn trim(text: &str) -> Result<&str, Infallible> {
        Ok(text.trim())
    }

    #[effect]
    async fn first<'a>(first: &'a str, _second: &str) -> Result<&'a str, Infallible> {
        Ok(first)
    }

    let text = String::from(" text ");
    let trimmed = block_on(trim(&text).run());
    let first = {
        let short = String::from("short");
        block_on(first(&text, &short).run())
    };

    assert_eq!(trimmed, Ok("text"));
    assert_eq!(first, Ok(" text "));
}

#[test]
fn an_effect_can_change_what_it_borrows() {
    #[effect]
    async fn append(numbers: &mut Vec<u32>, number: u32) -> Result<usize, Infallible> {
        numbers.push(number);
        Ok(numbers.len())
    }

    let mut numbers = vec![1];
    assert_eq!(block_on(append(&mut numbers, 2).run()), Ok(2));
    assert_eq!(block_on(append(&mut numbers, 3).run()), Ok(3));
    assert_eq!(numbers, [1, 2, 3]);
}

#[test]
fn generic_functions_need_no_bounds_that_their_body_does_not_need() {
    struct Opaque(Rc<u32>);

    #[effect]
    async fn identity<T>(value: T) -> Result<T, Infallible> {
        Ok(value)
    }

    #[effect]
    async fn last<T, const N: usize>(values: [T; N]) -> Result<Option<T>, Infallible> {
        Ok(values.into_iter().next_back())
    }

    let Ok(Opaque(number)) = block_on(identity(Opaque(Rc::new(7))).run());
    assert_eq!(*number, 7);
    let Ok(opaque) = block_on(last([Opaque(Rc::new(1)), Opaque(Rc::new(2))]).run());
    assert_eq!(opaque.map(|opaque| *opaque.0), Some(2));
}

#[test]
fn returned_values_are_coerced_like_in_an_async_fn() {
    type Described = Box<dyn Display>;

    #[effect]
    async fn describe(id: u64) -> Result<Described, Box<dyn Error>> {
        if id == 0 {
            return Err(Box::new(fmt::Error));
        }
        if id == 1 {
            return Ok(Box::new("one"));
        }
        Ok(Box::new(id))
    }

    let describe = |id| block_on(describe(id).run()).map(|description| description.to_string());

    assert!(describe(0).is_err());
    assert_eq!(describe(1).unwrap(), "one");
    assert_eq!(describe(2).unwrap(), "2");
}

#[test]
fn the_result_can_be_behind_an_alias() {
    #[effect]
    async fn read(fail: bool) -> io::Result<u64> {
        if fail {
            Err(io::ErrorKind::NotFound)?;
        }
        Ok(7)
    }

    assert_eq!(block_on(read(false).run()).unwrap(), 7);
    assert_eq!(
        block_on(read(true).run()).unwrap_err().kind(),
        io::ErrorKind::NotFound,
    );
}

struct Pair {
    first: Guard,
    _second: Guard,
}

macro_rules! declare_arguments {
    ($(#[$attribute:meta])* $name:ident) => {
        $(#[$attribute])*
        #[allow(unused_variables)]
        async fn $name(
            log: Log,
            suspend: bool,
            unused: Guard,
            _: Guard,
            Pair { first, .. }: Pair,
            mut replaced: Guard,
            moved: Guard,
        ) -> Result<(), &'static str> {
            let local = log.guard("local");
            drop(moved);
            assert_eq!(replaced.name, "replaced");
            replaced = log.guard("replacement");
            assert_eq!(replaced.name, "replacement");
            if suspend {
                pending::<()>().await;
            }
            if first.name == "early" {
                return Ok(());
            }
            (log.guard("temporary").name == "temporary")
                .then_some(())
                .ok_or("renamed")
        }
    };
}

declare_arguments!(native);
declare_arguments!(
    #[effect]
    effectful
);

#[test]
fn arguments_are_dropped_like_in_an_async_fn() {
    for name in ["first", "early"] {
        let log = Log::default();
        macro_rules! call {
            ($function:ident, $suspend:expr) => {
                $function(
                    log.clone(),
                    $suspend,
                    log.guard("unused"),
                    log.guard("wildcard"),
                    Pair {
                        first: log.guard(name),
                        _second: log.guard("second"),
                    },
                    log.guard("replaced"),
                    log.guard("moved"),
                )
            };
        }

        let expected = observe(&log, |suspend| {
            let future = call!(native, suspend);
            async { future.await.unwrap() }
        });
        let actual = observe(&log, |suspend| {
            let effect = call!(effectful, suspend);
            async { effect.run().await.unwrap() }
        });

        assert_eq!(expected.constructed, Vec::<&str>::new());
        assert_eq!(expected.dropped_unpolled.len(), 6);
        assert_eq!(expected.completed.contains(&"temporary"), name == "first");
        assert_eq!(actual, expected);
    }
}
