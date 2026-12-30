//! Compares how effectful functions end with how `async fn`s end.

#![allow(clippy::diverging_sub_expression, reason = "one of the ways to end")]

mod common;

use std::cell::Cell;
use std::fmt::{Debug, Display};
use std::future::{pending, ready};
use std::num::ParseIntError;
use std::task::Poll;

use common::{Guard, Log, observe};
use efekt::effect;
use pollster::block_on;

#[derive(Clone, Debug, PartialEq)]
enum Failure {
    Parse(ParseIntError),
    Stopped,
}

impl From<ParseIntError> for Failure {
    fn from(error: ParseIntError) -> Self {
        Self::Parse(error)
    }
}

#[derive(Clone, Copy, Debug)]
enum Exit {
    Tail,
    Return,
    ReturnInArgument,
    Convert,
    Poll,
    Macro,
}

const EXITS: [Exit; 6] = [
    Exit::Tail,
    Exit::Return,
    Exit::ReturnInArgument,
    Exit::Convert,
    Exit::Poll,
    Exit::Macro,
];

macro_rules! declare_exits {
    ($(#[$attribute:meta])* $name:ident $(, $hidden:ident)?) => {
        $(#[$attribute])*
        async fn $name(
            log: Log,
            exit: Exit,
            suspend: bool,
            _argument: Guard,
        ) -> Result<usize, Failure> {
            $(
                macro_rules! $hidden {
                    ($value:expr) => {
                        return Ok($value)
                    };
                }
            )?
            let _local = log.guard("local");
            if suspend {
                pending::<()>().await;
            }
            let mut steps = 0;
            'effect: loop {
                let _step = log.guard("step");
                match exit {
                    Exit::Tail if steps == 2 => break 'effect,
                    Exit::Tail => {}
                    Exit::Return if ready(true).await => return Ok(10),
                    #[allow(unreachable_code)]
                    Exit::ReturnInArgument => drop((log.guard("temporary"), return Ok(20))),
                    Exit::Convert => {
                        let parsed = (log.guard("temporary"), "x".parse::<usize>()?);
                        steps += parsed.1;
                    }
                    Exit::Poll => {
                        let number: Poll<usize> = Poll::Ready(Ok::<_, Failure>(1))?;
                        assert_eq!(number, Poll::Ready(1));
                        let _: Poll<usize> = Poll::Ready(Err(Failure::Stopped))?;
                    }
                    Exit::Macro => {
                        $($hidden!(30);)?
                        #[allow(unreachable_code)]
                        return Ok(30);
                    }
                    Exit::Return => {}
                }
                steps += 1;
            }
            Ok(steps)
        }
    };
}

declare_exits!(native);
declare_exits!(
    #[effect]
    visible
);
declare_exits!(
    #[effect]
    hidden,
    leave
);

#[test]
fn every_exit_has_the_same_result_and_drops_the_same_values() {
    for exit in EXITS {
        let log = Log::default();
        let result = Cell::new(None);
        let expected = observe(&log, |suspend| {
            let future = native(log.clone(), exit, suspend, log.guard("argument"));
            async { result.set(Some(future.await)) }
        });
        let expected = (expected, result.take());
        assert!(expected.1.is_some());

        let actual = observe(&log, |suspend| {
            let effect = visible(log.clone(), exit, suspend, log.guard("argument"));
            async { result.set(Some(effect.run().await)) }
        });
        assert_eq!((actual, result.take()), expected, "{exit:?}");

        let actual = observe(&log, |suspend| {
            let effect = hidden(log.clone(), exit, suspend, log.guard("argument"));
            async { result.set(Some(effect.run().await)) }
        });
        assert_eq!((actual, result.take()), expected, "{exit:?}");
    }
}

#[test]
fn exits_of_closures_blocks_and_items_are_their_own() {
    #[effect]
    async fn total() -> Result<usize, Failure> {
        fn item(text: &str) -> Result<usize, ParseIntError> {
            if text.is_empty() {
                return Ok(0);
            }
            Ok(text.parse::<usize>()? + 1)
        }
        let closure = |text: &str| -> Option<usize> {
            if text.is_ascii() {
                return Some(1);
            }
            Some(text.chars().next()?.len_utf8())
        };
        let block = async {
            if ready(true).await {
                return 3;
            }
            4
        };
        let inner = async || Ok::<_, ParseIntError>("5".parse::<usize>()?);
        Ok(item("1")? + closure("x").unwrap() + block.await + inner().await?)
    }

    assert_eq!(block_on(total().run()), Ok(2 + 1 + 3 + 5));
}

#[test]
fn a_result_is_coerced_at_every_exit() {
    #[effect]
    async fn show(number: u8) -> Result<Box<dyn Display>, Box<dyn Debug>> {
        if number == 0 {
            return Err(Box::new("zero"));
        }
        if number == 1 {
            return Ok(Box::new("one"));
        }
        Ok(Box::new(number))
    }

    let shown = |number| match block_on(show(number).run()) {
        Ok(value) => value.to_string(),
        Err(error) => format!("{error:?}"),
    };
    assert_eq!([0, 1, 2].map(shown), ["\"zero\"", "one", "2"]);
}

#[test]
fn a_function_need_not_reach_its_end() {
    #[effect]
    async fn stop() -> Result<usize, Failure> {
        return Err(Failure::Stopped);
    }

    #[effect]
    async fn retry(limit: usize) -> Result<usize, Failure> {
        let mut attempt = 0;
        loop {
            attempt += 1;
            if attempt == limit {
                return Ok(attempt);
            }
            if limit == 0 {
                stop().await?;
            }
        }
    }

    assert_eq!(block_on(stop().run()), Err(Failure::Stopped));
    assert_eq!(block_on(retry(3).run()), Ok(3));
    assert_eq!(block_on(retry(0).run()), Err(Failure::Stopped));
}
