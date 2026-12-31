//! Compares programs in one crate with the same programs in two crates.

use efekt_testing::compiler::{BATCH, Compiler, Failure, REASONS, Subject, in_batches};
use efekt_testing::profile::settings;
use efekt_testing::program::{Dialect, TOPICS};
use efekt_testing::render::RUNTIME;
use efekt_testing::search;
use efekt_testing::subject::compiler;
use hegel::{TestCase, generators as gs};

/// The other crate has a name that differs from its own.
const DECLARATIONS: &str = "\
#![allow(warnings)]
use efekt::effect;
use renamed::*;
";

fn module(index: usize, functions: &[String]) -> String {
    format!(
        "pub mod p{index} {{ use super::*;\n{}}}\n",
        functions.concat()
    )
}

/// What the compiler says about the last function, if it accepts the others.
type Decisions = Option<[Option<String>; 2]>;

/// Checks the last functions in the crate of the others, and in a crate that depends on it.
///
/// The library contains only the functions that compile, because it could not exist otherwise.
fn check(compiler: &Compiler, subjects: &[Subject]) -> Result<Vec<Decisions>, Failure> {
    let first = |errors: Vec<(usize, String)>| errors.into_iter().next().map(|(_, text)| text);
    let functions: Vec<_> = subjects.iter().map(Subject::functions).collect();
    let helpers = functions.iter().enumerate();
    let helpers =
        helpers.map(|(index, functions)| module(index, &functions[..functions.len() - 1]));
    let helpers: Vec<_> = helpers.collect();
    let errors = compiler.errors(RUNTIME, &helpers)?;
    let valid: Vec<_> = (0..subjects.len())
        .filter(|index| errors[*index].is_empty())
        .collect();

    let whole: Vec<_> = valid
        .iter()
        .map(|index| module(*index, &functions[*index]))
        .collect();
    let together = compiler.errors(RUNTIME, &whole)?;
    let library = valid.iter().map(|index| &*helpers[*index]);
    let library = [RUNTIME].into_iter().chain(library).collect::<String>();
    let consumers = valid.iter().map(|index| {
        let import = format!("use renamed::p{index}::*;\n");
        let last = functions[*index].last().cloned().unwrap_or_default();
        module(*index, &[import, last])
    });
    let consumers: Vec<_> = consumers.collect();
    let apart = compiler
        .with_library("renamed", &library)?
        .errors(DECLARATIONS, &consumers)?;

    let mut decisions = vec![None; subjects.len()];
    for ((index, together), apart) in valid.into_iter().zip(together).zip(apart) {
        decisions[index] = Some([first(together), first(apart)]);
    }
    Ok(decisions)
}

fn mistake(subject: &Subject, decisions: &Decisions) -> Option<String> {
    let [together, apart] = decisions.as_ref()?;
    let is_known = |message: &String| REASONS.iter().any(|reason| message.contains(reason));
    let is_same = together.is_some() == apart.is_some();
    let is_right = match apart {
        Some(message) => is_known(message),
        None => subject.violation().is_none(),
    };
    let describe = || {
        let source = subject.source();
        format!("{source}// in one crate: {together:?}\n// in two crates: {apart:?}")
    };
    (!is_same || !is_right).then(describe)
}

#[test]
fn a_contract_means_the_same_in_another_crate() {
    compare("extended", |_| Dialect::Extended);
}

#[test]
fn a_contract_for_an_outcome_means_the_same_in_another_crate() {
    compare("outcomes", |_| Dialect::Outcomes);
}

#[test]
fn a_stored_result_means_the_same_in_another_crate() {
    compare("locals", |tc| {
        let topics = gs::integers::<usize>().min_value(0);
        Dialect::Locals(TOPICS[tc.draw_silent(topics.max_value(TOPICS.len() - 1))])
    });
}

fn compare(name: &str, dialect: impl Fn(&TestCase) -> Dialect + Clone) {
    let compiler = compiler(env!("CARGO_TARGET_TMPDIR"));
    let settings = || settings(400, 4_000, 40_000);
    let examine = |subjects: &[Subject]| {
        let decisions = in_batches(BATCH, subjects, |subjects| check(&compiler, subjects));
        decisions.unwrap_or_else(|failure| panic!("{failure}"))
    };
    let draw = |tc: &TestCase| Subject::draw(tc, dialect(tc));
    let subjects = search::collect(settings(), draw);
    let decisions = examine(&subjects);
    let count = |is_accepted| {
        let decisions = decisions.iter().flatten();
        decisions
            .filter(|[_, apart]| apart.is_none() == is_accepted)
            .count()
    };
    println!(
        "{name}: {} accepted, {} rejected",
        count(true),
        count(false)
    );
    let failures = subjects.iter().zip(&decisions);
    let failures = failures.map(|(subject, decisions)| mistake(subject, decisions));
    let known: Vec<_> = subjects.iter().cloned().zip(failures).collect();
    search::report(settings(), draw, &known, |subject| {
        mistake(subject, &examine(std::slice::from_ref(subject))[0])
    });
}
