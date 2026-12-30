//! Compares what the compiler accepts with what programs do.

use std::collections::BTreeMap;

use efekt_testing::compiler::{Compiler, Decision, Subject};
use efekt_testing::contract::{Bound, Contract};
use efekt_testing::interpreter::{Execution, explore};
use efekt_testing::profile::settings;
use efekt_testing::program::{self, LABELS, Program};
use efekt_testing::render::Form;
use efekt_testing::search;
use hegel::TestCase;

const UNLIMITED: Contract = Contract([Bound::Unlimited; LABELS]);

fn compiler() -> Compiler {
    Compiler::new(env!("CARGO_TARGET_TMPDIR")).unwrap_or_else(|failure| panic!("{failure}"))
}

/// Adds contracts that are never too narrow for the functions before the last one.
fn subject(program: Program, contract: Contract) -> Subject {
    let helpers = 0..program.functions.len() - 1;
    let helpers = helpers.map(|function| {
        let executions = explore(&program, function);
        if executions.is_exhaustive {
            Contract::narrowest(&executions.all)
        } else {
            UNLIMITED
        }
    });
    let contracts = helpers.chain([contract]).collect();
    Subject { program, contracts }
}

/// The interpreter decides what the other tests expect, so it has to agree with programs that run.
#[test]
fn the_interpreter_agrees_with_compiled_programs() {
    let compiler = compiler();
    let forms = [Form::Plain, Form::Ungraded];
    let settings = || settings(240, 2_400, 12_000);
    let draw = |tc: &TestCase| subject(program::draw(tc, 3, 3), UNLIMITED);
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

/// An execution of the last function that violates its contract.
fn violation(subject: &Subject) -> Option<String> {
    let last = subject.program.functions.len() - 1;
    let executions = explore(&subject.program, last).all;
    let mut executions = executions.iter();
    let violation = executions.find(|execution| !subject.contracts[last].allows(execution));
    violation.map(Execution::describe)
}

/// What is wrong with the decision of the compiler.
fn mistake((subject, decision): &(Subject, Decision)) -> Option<String> {
    let reason = match (decision, violation(subject)) {
        (Decision::Invalid(message), _) => format!("invalid program: {message}"),
        (Decision::Accepted, Some(violation)) => format!("accepted, but violated by: {violation}"),
        _ => return None,
    };
    Some(format!("{}\n// {reason}", subject.source()))
}

fn print_statistics(compiler: &Compiler, checked: &[(Subject, Decision)]) {
    let mut statistics = BTreeMap::<_, usize>::new();
    for (subject, decision) in checked {
        let kind = match (decision, violation(subject)) {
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

/// The central property: a contract that an execution violates does not compile.
#[test]
fn no_contract_that_an_execution_violates_is_accepted() {
    let compiler = compiler();
    let settings = || settings(480, 10_000, 100_000);
    let draw = |tc: &TestCase| {
        let program = program::draw(tc, 3, 2);
        let executions = explore(&program, program.functions.len() - 1);
        let contract = Contract::draw(tc, &executions.all);
        subject(program, contract)
    };
    let drawn = search::collect(settings(), draw);
    let checked = check(&compiler, drawn.clone());
    print_statistics(&compiler, &checked);
    let known: Vec<_> = drawn.into_iter().zip(checked.iter().map(mistake)).collect();
    let examine = |subject: &Subject| mistake(&check(&compiler, vec![subject.clone()])[0]);
    search::report(settings(), draw, &known, examine);
}
