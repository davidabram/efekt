//! Generates many cases before anything is compiled, and shrinks those that fail.
//!
//! Starting the compiler for each case would take most of the time. So one run of Hegel only
//! collects the cases, which are then compiled together. If one of them fails, a second run with the
//! same seed generates the same cases again, and shrinks the failure with one program at a time.

use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt::Debug;
use std::process::Command;
use std::time::{Duration, Instant};
use std::{env, thread};

use hegel::{Hegel, Settings, TestCase};

use crate::{compiler, profile};

/// How long a failure is shrunk. The smallest one until then is reported.
const TIME_LIMIT: Duration = Duration::from_secs(60);

/// How many failures are printed before one of them is shrunk. They can have different causes, and the
/// first one must not hide the others.
const EXAMPLES: usize = 10;

/// Generates cases.
#[must_use]
pub fn collect<C>(settings: Settings, draw: impl Fn(&TestCase) -> C) -> Vec<C> {
    let cases = RefCell::new(Vec::new());
    Hegel::new(|tc: TestCase| cases.borrow_mut().push(draw(&tc)))
        .settings(settings)
        .run();
    cases.into_inner()
}

/// Describes how to run the current test again.
fn reproduction() -> String {
    let version = Command::new(env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()))
        .arg("--version")
        .output();
    let version = version.map(|output| String::from_utf8_lossy(&output.stdout).into_owned());
    let thread = thread::current();
    let variables = [profile::VARIABLE, compiler::SOURCE, "HEGEL_SEED"].into_iter();
    let variables = variables
        .filter_map(|name| env::var(name).ok().map(|value| format!("{name}={value} ")))
        .collect::<String>();
    format!(
        "toolchain: {}\nreproduce: {variables}cargo test -p efekt-testing {} -- --nocapture",
        version.as_deref().unwrap_or("unknown").trim(),
        thread.name().unwrap_or_default(),
    )
}

/// Shrinks the first case that fails, and reports it. Does nothing if there is none.
///
/// `known` are the cases that [`collect`] returned with the same arguments, and what is wrong with
/// them. `examine` finds out what is wrong with another case.
///
/// # Panics
///
/// Panics if a case fails.
pub fn report<C: Debug>(
    settings: Settings,
    draw: impl Fn(&TestCase) -> C,
    known: &[(C, Option<String>)],
    examine: impl Fn(&C) -> Option<String>,
) {
    let failures: Vec<_> = known
        .iter()
        .filter_map(|(_, failure)| failure.as_ref())
        .collect();
    let Some(first) = failures.first() else {
        return;
    };
    println!("{} of {} cases fail", failures.len(), known.len());
    for failure in failures.iter().take(EXAMPLES) {
        println!("a failure, before it is shrunk:\n{failure}");
    }
    println!("{}", reproduction());
    let results = known
        .iter()
        .map(|(case, failure)| (format!("{case:?}"), failure.clone()));
    let results = RefCell::new(results.collect::<HashMap<_, _>>());
    let start = Instant::now();
    Hegel::new(|tc: TestCase| {
        let case = draw(&tc);
        let key = format!("{case:?}");
        let result = results.borrow().get(&key).cloned();
        let failure = result.unwrap_or_else(|| {
            let is_late = start.elapsed() > TIME_LIMIT;
            let failure = if is_late { None } else { examine(&case) };
            results.borrow_mut().insert(key, failure.clone());
            failure
        });
        if let Some(failure) = failure {
            tc.note(&failure);
            panic!("a case fails");
        }
    })
    .settings(settings)
    .run();
    panic!("a case fails only if it is compiled together with others:\n{first}");
}
