//! Compares what the compiler accepts with what programs do.

use efekt_testing::compiler::{Compiler, Decision, Subject};
use efekt_testing::interpreter::{Execution, explore};
use efekt_testing::precision::{Report, digest};
use efekt_testing::profile::settings;
use efekt_testing::program::{self, Dialect};
use efekt_testing::render::Form;
use efekt_testing::search;
use efekt_testing::subject::{UNLIMITED, compiler};
use hegel::{TestCase, generators as gs};

/// The interpreter decides what the other tests expect, so it has to agree with programs that run.
#[test]
fn the_interpreter_agrees_with_compiled_programs() {
    agree(|tc| {
        let is_original = tc.draw_silent(gs::booleans());
        if is_original {
            Dialect::Original
        } else {
            Dialect::Extended
        }
    });
}

#[test]
fn the_interpreter_agrees_about_results() {
    agree(|_| Dialect::Outcomes);
}

/// Compares the outcome, the effects and the places where an execution waits.
fn agree(dialect: impl Fn(&TestCase) -> Dialect) {
    let compiler = compiler(env!("CARGO_TARGET_TMPDIR"));
    let forms = [Form::Plain, Form::Ungraded];
    let settings = || settings(480, 4_800, 24_000);
    let draw = |tc: &TestCase| {
        let dialect = dialect(tc);
        Subject::new(program::draw(tc, dialect, 3, 3), UNLIMITED)
    };
    let examine = |subjects: &[Subject]| {
        let results = compiler
            .run(subjects, &forms)
            .unwrap_or_else(|failure| panic!("{failure}"));
        let results = subjects.iter().zip(results).map(|(subject, results)| {
            let executions = explore(&subject.program, subject.program.functions.len() - 1);
            let expected: Vec<_> = executions.all.iter().map(Execution::describe).collect();
            let wrong = forms
                .iter()
                .zip(results)
                .find(|(_, actual)| *actual != expected);
            wrong.map(|(form, actual)| {
                let source = subject.source();
                format!("{source}\nexpected: {expected:?}\n{form:?}: {actual:?}")
            })
        });
        results.collect::<Vec<_>>()
    };

    let subjects = search::collect(settings(), draw);
    let failures = examine(&subjects);
    let executions = subjects.iter().map(|subject| {
        explore(&subject.program, subject.program.functions.len() - 1)
            .all
            .len()
    });
    println!(
        "{} programs, {} executions, {} compilations",
        subjects.len(),
        executions.sum::<usize>(),
        compiler.runs(),
    );
    let known: Vec<_> = subjects.into_iter().zip(failures).collect();
    let examine = |subject: &Subject| examine(std::slice::from_ref(subject)).remove(0);
    search::report(settings(), draw, &known, examine);
}

/// Checks the last function of each program, and returns the programs as they were checked.
///
/// If the compiler rejects another function, it gets a contract without any limit.
fn check(compiler: &Compiler, mut subjects: Vec<Subject>) -> Vec<(Subject, Decision)> {
    let check = |subjects: &[Subject]| {
        let decisions = compiler.check(subjects);
        decisions.unwrap_or_else(|failure| panic!("{failure}"))
    };
    let mut decisions = check(&subjects);
    let undecided: Vec<_> = (0..subjects.len())
        .filter(|index| matches!(decisions[*index], Decision::Undecided(_)))
        .collect();
    for index in &undecided {
        if let Some((_, helpers)) = subjects[*index].contracts.split_last_mut() {
            helpers.fill(UNLIMITED);
        }
    }
    let loose: Vec<_> = undecided
        .iter()
        .map(|index| subjects[*index].clone())
        .collect();
    for (index, decision) in undecided.into_iter().zip(check(&loose)) {
        decisions[index] = decision;
    }
    subjects.into_iter().zip(decisions).collect()
}

/// What is wrong with the decision of the compiler.
fn mistake((subject, decision): &(Subject, Decision)) -> Option<String> {
    subject.mistake(decision)
}

/// The central property: a contract that an execution violates does not compile.
fn verify(dialect: Dialect) -> Report {
    let compiler = compiler(env!("CARGO_TARGET_TMPDIR"));
    let settings = || settings(2_000, 20_000, 200_000);
    let draw = |tc: &TestCase| Subject::draw(tc, dialect);
    let drawn = search::collect(settings(), draw);
    let checked = check(&compiler, drawn.clone());
    let report = Report::new(&checked).unwrap_or_else(|failure| panic!("{failure}"));
    println!(
        "{dialect:?} programs: {}, digest: {:016x}, compilations: {}\n{report}",
        drawn.len(),
        digest(&drawn),
        compiler.runs()
    );
    let known: Vec<_> = drawn.into_iter().zip(checked.iter().map(mistake)).collect();
    let examine = |subject: &Subject| mistake(&check(&compiler, vec![subject.clone()])[0]);
    search::report(settings(), draw, &known, examine);
    report
}

/// These programs are always the same, so that versions of the compiler can be compared.
#[test]
fn no_contract_that_an_execution_violates_is_accepted() {
    verify(Dialect::Original);
}

#[test]
fn no_contract_of_a_larger_language_is_accepted_by_mistake() {
    verify(Dialect::Extended);
}

#[test]
fn no_contract_for_an_outcome_is_accepted_by_mistake() {
    verify(Dialect::Outcomes);
}
