//! Compares the arithmetic with types with ordinary arithmetic.

use efekt_testing::algebra::{Flow, Term, draw_law, render};
use efekt_testing::compiler::{Compiler, Failure, in_batches, source};
use efekt_testing::profile::settings;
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

/// Unlike whole functions, a flow is rejected only if it has to be.
#[test]
fn a_flow_is_accepted_exactly_if_its_ranges_are_allowed() {
    let compiler = compiler();
    let settings = || settings(1_000, 10_000, 100_000);
    let examine = |flows: &[Flow]| {
        let sources = flows.iter().enumerate();
        let sources = sources.map(|(index, flow)| flow.render(&format!("f{index}")));
        let sources: Vec<_> = sources.collect();
        let errors = errors(&compiler, FLOWS, &sources);
        let results = flows.iter().zip(&sources).zip(errors);
        let results = results.map(|((flow, source), error)| {
            let is_expected = match &error {
                None => flow.is_allowed(),
                Some(error) => {
                    let reasons = ["budget exceeded", "count mismatch", "undeclared effect"];
                    !flow.is_allowed() && reasons.iter().any(|reason| error.contains(reason))
                }
            };
            (!is_expected).then(|| format!("{source}// the compiler says: {error:?}"))
        });
        results.collect::<Vec<_>>()
    };
    let flows = search::collect(settings(), Flow::draw);
    let failures = examine(&flows);
    let allowed = flows.iter().filter(|flow| flow.is_allowed()).count();
    println!(
        "{} flows, {allowed} of them allowed, {} compilations",
        flows.len(),
        compiler.runs(),
    );
    let known: Vec<_> = flows.into_iter().zip(failures).collect();
    let examine = |flow: &Flow| examine(std::slice::from_ref(flow)).remove(0);
    search::report(settings(), Flow::draw, &known, examine);
}
