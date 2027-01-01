//! Compares contracts that do not mention outcomes with the same contracts for each outcome.
//!
//! `Read = at_most(4)` means the same as `on_ok(Read = at_most(4)), on_err(Read = at_most(4))`. So the
//! compiler has to decide the same, whatever the function does with the outcomes of its operations.

use efekt_testing::compiler::{Compiler, Decision, Subject};
use efekt_testing::contract::{Bound, Contract, Notation};
use efekt_testing::interpreter::{Execution, explore};
use efekt_testing::precision::is_about_names;
use efekt_testing::profile::settings;
use efekt_testing::program::{self, Dialect, TOPICS};
use efekt_testing::search;
use efekt_testing::subject::compiler;
use hegel::{TestCase, generators as gs};

fn number(tc: &TestCase, greatest: usize) -> usize {
    tc.draw_silent(gs::integers::<usize>().min_value(0).max_value(greatest))
}

/// Generates a contract that the executions fulfill, with every kind of bound. Most of the bounds have no
/// other one of their kind that is narrower.
fn right(tc: &TestCase, executions: &[Execution]) -> Contract {
    let Contract { success, .. } = Contract::narrowest(executions);
    Contract::flat(success.map(|narrowest| {
        let (least, greatest) = narrowest.range();
        match number(tc, 9) {
            0..=2 => Bound::AtMost(greatest),
            3 | 4 => Bound::AtLeast(least),
            5 | 6 => Bound::Between(least, greatest),
            7 => Bound::Unlimited,
            _ => narrowest,
        }
    }))
}

/// Generates a program whose last contract does not mention outcomes, although the others do.
fn draw(tc: &TestCase) -> Subject {
    let dialect = match number(tc, 4) {
        0 => Dialect::Outcomes,
        _ => Dialect::Locals(TOPICS[number(tc, TOPICS.len() - 1)]),
    };
    let program = program::draw(tc, dialect, 3, 2);
    let executions = explore(&program, program.functions.len() - 1).all;
    let contract = if number(tc, 2) > 0 {
        right(tc, &executions)
    } else {
        Contract::draw(tc, &program, &executions)
    };
    Subject::with_notation(program, contract, |_| Notation::Split)
}

/// The same program with the bounds of its last contract for each outcome.
fn explicit(flat: &Subject) -> Subject {
    let mut subject = flat.clone();
    for contract in subject.contracts.iter_mut().rev().take(1) {
        contract.notation = Notation::Split;
    }
    subject
}

/// Whether both decisions are the same. Only whoever relies on a name can find out that it is a wrong one,
/// and a contract without outcomes does so only if something depends on them.
fn is_same(flat: &Decision, explicit: &Decision) -> bool {
    match (flat, explicit) {
        (Decision::Accepted, Decision::Accepted) => true,
        (Decision::Accepted, Decision::Rejected(message) | Decision::Undecided(message)) => {
            is_about_names(message)
        }
        (_, decision) => *decision != Decision::Accepted,
    }
}

fn examine(compiler: &Compiler, cases: &[Subject]) -> Vec<Option<String>> {
    let subjects = cases.iter().cloned().chain(cases.iter().map(explicit));
    let subjects: Vec<_> = subjects.collect();
    let decisions = compiler.check(&subjects);
    let decisions = decisions.unwrap_or_else(|failure| panic!("{failure}"));
    let (flat, explicit) = decisions.split_at(cases.len());
    if cases.len() > 1 {
        let count = |is_right: bool, is_flat: bool, is_explicit: bool| {
            let decisions = cases.iter().zip(flat.iter().zip(explicit));
            let decisions = decisions.filter(|(subject, (flat, explicit))| {
                subject.violation().is_none() == is_right
                    && (**flat == Decision::Accepted) == is_flat
                    && (**explicit == Decision::Accepted) == is_explicit
            });
            decisions.count()
        };
        for (is_right, name) in [(true, "right"), (false, "wrong")] {
            println!(
                "{name} contracts, accepted in both forms: {}, only without outcomes: {}, \
                 only with outcomes: {}, in neither form: {}",
                count(is_right, true, true),
                count(is_right, true, false),
                count(is_right, false, true),
                count(is_right, false, false),
            );
        }
    }
    let results = cases.iter().enumerate().map(|(index, subject)| {
        let other = &subjects[cases.len() + index];
        let (flat, explicit) = (&flat[index], &explicit[index]);
        let mistake = subject.mistake(flat).or_else(|| other.mistake(explicit));
        mistake.or_else(|| {
            let source = subject.source();
            (!is_same(flat, explicit))
                .then(|| format!("{source}// {flat:?}\n\n// with outcomes: {explicit:?}"))
        })
    });
    results.collect()
}

#[test]
fn both_forms_of_a_contract_mean_the_same() {
    let compiler = compiler(env!("CARGO_TARGET_TMPDIR"));
    let settings = || settings(500, 4_000, 40_000);
    let cases = search::collect(settings(), draw);
    let failures = examine(&compiler, &cases);
    let known: Vec<_> = cases.into_iter().zip(failures).collect();
    let examine = |case: &_| examine(&compiler, std::slice::from_ref(case)).remove(0);
    search::report(settings(), draw, &known, examine);
}
