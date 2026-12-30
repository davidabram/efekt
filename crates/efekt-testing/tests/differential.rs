//! Compares what the compiler accepts with what programs do.

use std::collections::BTreeMap;

use efekt_testing::compiler::{Compiler, Decision, Subject};
use efekt_testing::interpreter::{Execution, explore};
use efekt_testing::profile::settings;
use efekt_testing::program;
use efekt_testing::render::Form;
use efekt_testing::search;
use efekt_testing::subject::{UNLIMITED, compiler};
use hegel::TestCase;

/// The interpreter decides what the other tests expect, so it has to agree with programs that run.
#[test]
fn the_interpreter_agrees_with_compiled_programs() {
    let compiler = compiler(env!("CARGO_TARGET_TMPDIR"));
    let forms = [Form::Plain, Form::Ungraded];
    let settings = || settings(240, 2_400, 12_000);
    let draw = |tc: &TestCase| Subject::new(program::draw(tc, 3, 3), UNLIMITED);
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

fn print_statistics(compiler: &Compiler, checked: &[(Subject, Decision)]) {
    let mut statistics = BTreeMap::<_, usize>::new();
    for (subject, decision) in checked {
        let kind = match (decision, subject.violation()) {
            (Decision::Invalid(_), _) => "invalid",
            (Decision::Undecided(_), _) => "undecided",
            (Decision::Rejected(_), Some(_)) => "violated and rejected",
            (Decision::Accepted, Some(_)) => "violated but accepted",
            (Decision::Rejected(_), None) => "fulfilled but rejected",
            (Decision::Accepted, None) => "fulfilled and accepted",
        };
        *statistics.entry(kind).or_default() += 1;
        let executions = explore(&subject.program, subject.program.functions.len() - 1);
        *statistics.entry("executions").or_default() += executions.all.len();
        *statistics.entry("exhaustive").or_default() += usize::from(executions.is_exhaustive);
    }
    println!("{} compilations, {statistics:#?}", compiler.runs());
}

/// What is wrong with the decision of the compiler.
fn mistake((subject, decision): &(Subject, Decision)) -> Option<String> {
    subject.mistake(decision)
}

/// The central property: a contract that an execution violates does not compile.
#[test]
fn no_contract_that_an_execution_violates_is_accepted() {
    let compiler = compiler(env!("CARGO_TARGET_TMPDIR"));
    let settings = || settings(2_000, 20_000, 200_000);
    let drawn = search::collect(settings(), Subject::draw);
    let checked = check(&compiler, drawn.clone());
    print_statistics(&compiler, &checked);
    let known: Vec<_> = drawn.into_iter().zip(checked.iter().map(mistake)).collect();
    let examine = |subject: &Subject| mistake(&check(&compiler, vec![subject.clone()])[0]);
    search::report(settings(), Subject::draw, &known, examine);
}
