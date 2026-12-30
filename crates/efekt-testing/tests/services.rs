//! Checks which service an accessor stands for.

use std::fmt::Write as _;

use efekt_testing::compiler::{Compiler, Failure, in_batches};
use efekt_testing::profile::settings;
use efekt_testing::search;
use hegel::{TestCase, generators as gs};

const DECLARATIONS: &str = "\
#![allow(warnings)]
use efekt::{effect, service};
pub struct Read;
";

/// The names of the traits. The accessor of the first one is `store()`.
const NAMES: [&str; 2] = ["Store", "Cache"];

/// A function that calls a service, and requires others too.
#[derive(Clone, Debug)]
struct Call {
    /// For each service in the order of `#[requires]`, its name and how often it reads.
    services: Vec<(usize, usize)>,
    /// The name of the service that the function calls.
    name: usize,
    /// How often the function is declared to read.
    count: usize,
}

impl Call {
    fn draw(tc: &TestCase) -> Self {
        let number = |greatest: usize| {
            tc.draw_silent(gs::integers::<usize>().min_value(0).max_value(greatest))
        };
        let length = 1 + number(3);
        let services: Vec<_> = (0..length).map(|_| (number(1), number(3))).collect();
        let (name, count) = services[number(length - 1)];
        let count = if number(1) == 0 { count } else { number(3) };
        Self {
            services,
            name,
            count,
        }
    }

    /// The error, if there should be one.
    fn expected(&self) -> Option<&'static str> {
        let mut candidates = self.services.iter().filter(|(name, _)| *name == self.name);
        match (candidates.next(), candidates.next()) {
            (Some(_), Some(_)) => Some("ambiguous service accessor"),
            (Some((_, count)), None) if *count > self.count => Some("effect budget exceeded"),
            (Some((_, count)), None) if *count < self.count => Some("effect count mismatch"),
            _ => None,
        }
    }

    fn render(&self, module: usize) -> String {
        let mut text = format!("pub mod s{module} {{ use super::*;\n");
        let mut requirements = Vec::new();
        for (index, (name, count)) in self.services.iter().enumerate() {
            let name = NAMES[*name];
            let count = if *count == 0 {
                String::new()
            } else {
                format!("Read = {count}")
            };
            let _ = writeln!(
                text,
                "pub mod m{index} {{ use super::*;\n#[service]\npub trait {name} {{\n\
                 #[emits({count})]\nasync fn go(&self) -> Result<u8, u8>;\n}}\n}}"
            );
            requirements.push(format!("m{index}::{name}"));
        }
        let _ = writeln!(
            text,
            "#[effect]\n#[requires({})]\n#[effects(Read = exactly({}))]\n\
             pub async fn call() -> Result<u8, u8> {{ env.{}().go().await }}\n}}",
            requirements.join(", "),
            self.count,
            NAMES[self.name].to_lowercase(),
        );
        text
    }
}

/// The order of the requirements does not matter, because the expectation does not depend on it.
#[test]
fn an_accessor_stands_for_the_only_service_with_its_name() {
    let compiler = Compiler::new(env!("CARGO_TARGET_TMPDIR"));
    let compiler = compiler.unwrap_or_else(|failure| panic!("{failure}"));
    let settings = || settings(300, 3_000, 30_000);
    let examine = |calls: &[Call]| -> Result<Vec<_>, Failure> {
        let sources = calls.iter().enumerate();
        let sources: Vec<_> = sources.map(|(index, call)| call.render(index)).collect();
        let errors = compiler.errors(DECLARATIONS, &sources)?;
        let results = calls.iter().zip(sources).zip(errors);
        let results = results.map(|((call, source), errors)| {
            let is_expected = match call.expected() {
                None => errors.is_empty(),
                Some(reason) => errors.iter().any(|(_, message)| message.contains(reason)),
            };
            let expected = call.expected();
            (!is_expected).then(|| format!("{source}// expected: {expected:?}\n// {errors:?}"))
        });
        Ok(results.collect())
    };
    let calls = search::collect(settings(), Call::draw);
    let failures = in_batches(100, &calls, examine).unwrap_or_else(|failure| panic!("{failure}"));
    println!(
        "{} functions, {} compilations",
        calls.len(),
        compiler.runs()
    );
    let known: Vec<_> = calls.into_iter().zip(failures).collect();
    search::report(settings(), Call::draw, &known, |call| {
        let failures = examine(std::slice::from_ref(call));
        failures
            .unwrap_or_else(|failure| panic!("{failure}"))
            .remove(0)
    });
}
