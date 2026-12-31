//! Compares the arithmetic with types with ordinary arithmetic.

use std::fmt::Debug;

use efekt_testing::algebra::{Entry, Flow, Grade, Kind, Term, Weakening, draw_law, render};
use efekt_testing::compiler::{Compiler, Failure, in_batches, source};
use efekt_testing::contract::{Bound, Contract};
use efekt_testing::precision::is_about_effects;
use efekt_testing::profile::settings;
use efekt_testing::program::LABELS;
use efekt_testing::search;
use hegel::TestCase;

/// Uses the file of `efekt` itself, because it does not export the arithmetic.
fn arithmetic() -> String {
    format!(
        "#![allow(dead_code)]\n\
         mod grade {{\n\
         pub struct Times<const DIGIT: u8, T = ()>(core::marker::PhantomData<T>);\n\
         pub enum WithoutLimit {{}}\n\
         #[path = \"{}\"]\n\
         pub mod count;\n\
         }}\n\
         use grade::{{Times, WithoutLimit, count::*}};\n\
         struct Same<T>(core::marker::PhantomData<T>);\n",
        source().join("crates/efekt/src/grade/count.rs").display(),
    )
}

const FLOWS: &str = "\
#![allow(warnings)]
use efekt::__private::*;
use efekt::grade::*;
use efekt::{Computation, Effect};
pub struct Read;
pub struct Write;
pub struct Network;
pub struct Email;
";

fn compiler() -> Compiler {
    Compiler::new(env!("CARGO_TARGET_TMPDIR")).unwrap_or_else(|failure| panic!("{failure}"))
}

/// Finds the first error in each item.
fn errors(compiler: &Compiler, declarations: &str, items: &[String]) -> Vec<Option<String>> {
    let first = |items: &[String]| -> Result<Vec<_>, Failure> {
        let errors = compiler.errors(declarations, items)?;
        let first = |errors: Vec<(_, _)>| errors.into_iter().next().map(|(_, message)| message);
        Ok(errors.into_iter().map(first).collect())
    };
    in_batches(500, items, first).unwrap_or_else(|failure| panic!("{failure}"))
}

/// An equation of types, which compiles only if both sides are the same.
fn equation((left, right): &(String, String)) -> String {
    format!("const _: fn(Same<{left}>) -> Same<{right}> = |same| same;\n")
}

/// Checks equations, and shrinks one that does not compile.
fn equations(draw: impl Fn(&TestCase) -> (String, String)) {
    let compiler = compiler();
    let arithmetic = arithmetic();
    let settings = || settings(5_000, 50_000, 500_000);
    let equations = search::collect(settings(), &draw);
    let sources: Vec<_> = equations.iter().map(equation).collect();
    let errors = errors(&compiler, &arithmetic, &sources);
    println!(
        "{} equations, {} compilations",
        equations.len(),
        compiler.runs()
    );
    let failures = sources.into_iter().zip(errors);
    let failures = failures.map(|(source, error)| error.map(|error| source + &error));
    let known: Vec<_> = equations.into_iter().zip(failures).collect();
    search::report(settings(), draw, &known, |case| {
        let source = equation(case);
        let error = self::errors(&compiler, &arithmetic, std::slice::from_ref(&source)).remove(0);
        error.map(|error| source + &error)
    });
}

#[test]
fn a_term_has_the_value_of_ordinary_arithmetic() {
    equations(|tc| {
        let term = Term::draw(tc, 3);
        (term.render(), render(term.value()))
    });
}

#[test]
fn the_laws_of_grades_hold() {
    equations(|tc| {
        let (law, left, right) = draw_law(tc);
        assert_eq!(left.value(), right.value(), "{law}");
        (left.render(), right.render())
    });
}

/// What is wrong with the decision of the compiler about a function, if it has this error.
fn mistake(source: &str, is_allowed: bool, error: Option<&String>) -> Option<String> {
    let is_expected = match error {
        None => is_allowed,
        Some(error) => !is_allowed && is_about_effects(error),
    };
    (!is_expected).then(|| format!("{source}// the compiler says: {error:?}"))
}

/// Checks that functions compile exactly if they are allowed.
fn agree<C: Debug>(
    draw: impl Fn(&TestCase) -> C,
    render: impl Fn(&C, &str) -> String,
    is_allowed: impl Fn(&C) -> bool,
) {
    let compiler = compiler();
    let settings = || settings(1_000, 10_000, 100_000);
    let examine = |cases: &[C]| {
        let sources = cases.iter().enumerate();
        let sources = sources.map(|(index, case)| render(case, &format!("f{index}")));
        let sources: Vec<_> = sources.collect();
        let errors = errors(&compiler, FLOWS, &sources);
        let results = cases.iter().zip(&sources).zip(errors);
        let results = results
            .map(|((case, source), error)| mistake(source, is_allowed(case), error.as_ref()));
        results.collect::<Vec<_>>()
    };
    let cases = search::collect(settings(), &draw);
    let failures = examine(&cases);
    let allowed = cases.iter().filter(|case| is_allowed(case)).count();
    println!(
        "{} functions, {allowed} of them allowed, {} compilations",
        cases.len(),
        compiler.runs(),
    );
    let known: Vec<_> = cases.into_iter().zip(failures).collect();
    let examine = |case: &C| examine(std::slice::from_ref(case)).remove(0);
    search::report(settings(), draw, &known, examine);
}

/// Unlike whole functions, a flow is rejected only if it has to be.
#[test]
fn a_flow_is_accepted_exactly_if_its_ranges_are_allowed() {
    agree(
        |tc| Flow::draw(tc, Kind::Flat),
        Flow::render,
        Flow::is_allowed,
    );
}

#[test]
fn a_flow_with_outcomes_is_accepted_exactly_if_its_ranges_are_allowed() {
    agree(
        |tc| Flow::draw(tc, Kind::ByOutcome),
        Flow::render,
        Flow::is_allowed,
    );
}

#[test]
fn a_grade_satisfies_exactly_the_contracts_that_allow_it() {
    agree(Weakening::draw, Weakening::render, Weakening::is_allowed);
}

/// Adds every grade that consists of up to two of these grades.
fn compose(grades: &[Grade], entry: Entry) -> Vec<Grade> {
    let mut composed = grades.to_vec();
    for grade in grades {
        let first = || Box::new(grade.clone());
        composed.extend([Grade::Optional(first()), Grade::Before(entry, first())]);
        for second in grades {
            let second = || Box::new(second.clone());
            composed.extend([
                Grade::Then(first(), second()),
                Grade::AndThen(first(), second()),
                Grade::OrElse(first(), second()),
            ]);
        }
    }
    composed
}

/// The narrowest contract of a grade that contains only the first label, and every contract that is
/// too narrow by one.
fn contracts(grade: &Grade) -> Vec<Contract> {
    let ranges = grade.follow(Some([(0, 0); LABELS]));
    let ranges = ranges.map(|ranges| ranges.unwrap_or_default()[0]);
    let narrowest = ranges.map(|(least, greatest)| Bound::Between(least, greatest));
    let mut bounds = vec![narrowest];
    for (outcome, (least, greatest)) in ranges.into_iter().enumerate() {
        let fewer = greatest.checked_sub(1).map(Bound::AtMost);
        for bound in std::iter::once(Bound::AtLeast(least + 1)).chain(fewer) {
            let mut narrow = narrowest;
            narrow[outcome] = bound;
            bounds.push(narrow);
        }
    }
    let contracts = bounds.into_iter().map(|[success, failure]| {
        let mut contract = Contract::flat([Bound::Undeclared; LABELS]);
        contract.success[0] = success;
        contract.failure[0] = failure;
        contract
    });
    contracts.collect()
}

/// Random grades rarely contain two compositions within each other that matter for the contract.
#[test]
fn every_small_grade_satisfies_exactly_the_contracts_that_allow_it() {
    let entry = (0, [Bound::Exactly(2), Bound::Exactly(1)]);
    let same = (0, [Bound::Exactly(1); 2]);
    let lists = [entry, same].map(|entry| Grade::List(vec![entry]));
    let grades = compose(&compose(&lists, entry), entry);
    let cases = grades.iter().flat_map(|grade| {
        let contracts = contracts(grade).into_iter();
        contracts.map(|contract| Weakening {
            grade: grade.clone(),
            contract,
        })
    });
    let cases: Vec<_> = cases.collect();
    let sources = cases.iter().enumerate();
    let sources = sources.map(|(index, case)| case.render(&format!("f{index}")));
    let sources: Vec<_> = sources.collect();
    let errors = errors(&compiler(), FLOWS, &sources);
    let results = cases.iter().zip(&sources).zip(&errors);
    let mistakes = results
        .filter_map(|((case, source), error)| mistake(source, case.is_allowed(), error.as_ref()));
    let mistakes: Vec<_> = mistakes.collect();
    println!("{} grades, {} contracts", grades.len(), cases.len());
    assert!(
        mistakes.is_empty(),
        "{} mistakes\n{}",
        mistakes.len(),
        mistakes[0]
    );
}
