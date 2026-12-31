//! Compares what the compiler accepts with what programs do.

use efekt_testing::Program;
use efekt_testing::compiler::{Compiler, Decision, Subject};
use efekt_testing::contract::{Contract, Notation};
use efekt_testing::interpreter::{Execution, explore};
use efekt_testing::precision::{Report, digest};
use efekt_testing::profile::settings;
use efekt_testing::program::{self, Dialect, TOPICS, Topic};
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

#[test]
fn the_interpreter_agrees_about_variables() {
    agree(|tc| {
        let index = gs::integers::<usize>().min_value(0);
        Dialect::Locals(TOPICS[tc.draw_silent(index.max_value(TOPICS.len() - 1))])
    });
}

/// Contracts that differ for each outcome, so that the functions contain everything that checks them.
fn with_outcomes(program: Program) -> Subject {
    let contract = Contract {
        notation: Notation::Split,
        ..UNLIMITED
    };
    Subject::with_notation(program, contract, |_| Notation::Split)
}

/// Compares the outcome, the effects and the places where an execution waits.
///
/// A contract must not change them, so the programs that the compiler accepts with one also run.
fn agree(dialect: impl Fn(&TestCase) -> Dialect) {
    let compiler = compiler(env!("CARGO_TARGET_TMPDIR"));
    let forms = [Form::Plain, Form::Ungraded, Form::Graded];
    let settings = || settings(480, 4_800, 24_000);
    let draw = |tc: &TestCase| {
        let dialect = dialect(tc);
        let program = program::draw(tc, dialect, 3, 3);
        if dialect.has_outcomes() {
            with_outcomes(program)
        } else {
            Subject::new(program, UNLIMITED)
        }
    };
    let run = |subjects: &[Subject], forms: &[Form]| {
        let results = compiler.run(subjects, forms);
        results.unwrap_or_else(|failure| panic!("{failure}"))
    };
    let examine = |subjects: &[Subject]| {
        let checked = check(&compiler, subjects.to_vec()).into_iter().enumerate();
        let is_accepted = |(_, (_, decision)): &(_, (_, _))| *decision == Decision::Accepted;
        let (accepted, others): (Vec<_>, Vec<_>) = checked.partition(is_accepted);
        if subjects.len() > 1 {
            println!("{} programs also run with a contract", accepted.len());
        }
        let mut failures = vec![None; subjects.len()];
        for (checked, forms) in [(accepted, &forms[..]), (others, &forms[..2])] {
            let (indices, subjects): (Vec<_>, Vec<_>) = checked
                .into_iter()
                .map(|(index, (subject, _))| (index, subject))
                .unzip();
            let results = run(&subjects, forms);
            for ((index, subject), results) in indices.into_iter().zip(&subjects).zip(results) {
                let executions = explore(&subject.program, subject.program.functions.len() - 1);
                let expected: Vec<_> = executions.all.iter().map(Execution::describe).collect();
                let mut results = forms.iter().zip(results);
                let wrong = results.find(|(_, actual)| *actual != expected);
                failures[index] = wrong.map(|(form, actual)| {
                    let source = subject.source();
                    format!("{source}\nexpected: {expected:?}\n{form:?}: {actual:?}")
                });
            }
        }
        failures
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
fn verify(dialect: Dialect, cases: u64) -> Report {
    let compiler = compiler(env!("CARGO_TARGET_TMPDIR"));
    let settings = || settings(cases, cases * 10, cases * 100);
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
    verify(Dialect::Original, 2_000);
}

#[test]
fn no_contract_of_a_larger_language_is_accepted_by_mistake() {
    verify(Dialect::Extended, 2_000);
}

#[test]
fn no_contract_for_an_outcome_is_accepted_by_mistake() {
    verify(Dialect::Outcomes, 2_000);
}

/// Each topic is measured on its own, because the compiler follows some of them better than others.
mod no_contract_is_accepted_by_mistake {
    use super::{Dialect, Topic, verify};

    #[test]
    fn if_a_variable_is_forwarded() {
        verify(Dialect::Locals(Topic::Forwarding), 500);
    }

    #[test]
    fn if_several_outcomes_are_unknown() {
        verify(Dialect::Locals(Topic::Pending), 500);
    }

    #[test]
    fn if_variables_share_names() {
        verify(Dialect::Locals(Topic::Names), 500);
    }

    #[test]
    fn if_operations_precede_an_inspection() {
        verify(Dialect::Locals(Topic::Intervening), 500);
    }

    #[test]
    fn if_loops_contain_variables() {
        verify(Dialect::Locals(Topic::Loops), 500);
    }

    #[test]
    fn if_conditions_combine_results() {
        verify(Dialect::Locals(Topic::Combined), 500);
    }

    #[test]
    fn if_variables_change() {
        verify(Dialect::Locals(Topic::Invalid), 500);
    }

    #[test]
    fn if_variables_are_anywhere() {
        verify(Dialect::Locals(Topic::Mixed), 500);
    }
}
