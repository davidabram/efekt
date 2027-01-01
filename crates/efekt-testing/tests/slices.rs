//! Compares contracts that depend on the lengths of slices with what programs do for these lengths.

use std::fmt::Write as _;

use efekt_testing::compiler::{Compiler, Failure, in_batches};
use efekt_testing::precision::is_about_effects;
use efekt_testing::profile::settings;
use efekt_testing::search;
use efekt_testing::slices::{
    Contract, DECIDE, DECLARATIONS, Execution, Function, LENGTH, SCRIPTS, Statements, WORLD,
    forwarding,
};
use efekt_testing::subject::compiler;
use hegel::TestCase;

/// A function, and another one in a different crate that it can call.
#[derive(Clone, Debug)]
struct Case {
    helper: (Function, Contract),
    user: (Function, Contract),
}

impl Case {
    fn draw(tc: &TestCase) -> Self {
        let helper = Function::draw(tc, false);
        let contract = Contract::around(tc, &helper.run(None));
        let user = Function::draw(tc, true);
        let narrow = Contract::draw(tc, &user.run(Some(&helper)));
        Self {
            helper: (helper, contract),
            user: (user, narrow),
        }
    }

    fn violation(&self) -> Option<Execution> {
        let (user, contract) = &self.user;
        let mut executions = user.run(Some(&self.helper.0)).into_iter();
        executions.find(|execution| !contract.allows(execution))
    }

    fn helper(&self, index: usize) -> String {
        let (function, contract) = &self.helper;
        let name = format!("helper{index}");
        function.render(&name, contract, "") + &forwarding(&name, contract)
    }

    fn user(&self, index: usize) -> String {
        let (function, contract) = &self.user;
        let helper = format!("library::helper{index}");
        function.render(&format!("user{index}"), contract, &helper)
    }
}

/// What the compiler says about a case.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Decision {
    Accepted,
    Rejected(String),
    /// The contract of the function in the other crate was already rejected.
    Undecided,
}

/// Compiles the first functions as a library, and the others as crates that use it.
fn decide(compiler: &Compiler, cases: &[Case]) -> Result<Vec<Decision>, Failure> {
    let helpers = cases.iter().enumerate();
    let helpers: Vec<_> = helpers.map(|(index, case)| case.helper(index)).collect();
    let errors = compiler.errors(DECLARATIONS, &helpers)?;
    for (source, error) in helpers.iter().zip(&errors) {
        if let Some((_, message)) = error.iter().find(|(_, message)| !is_about_effects(message)) {
            return Err(Failure::Crash(format!("{source}{message}")));
        }
    }
    let is_accepted = |(source, errors): (_, &Vec<_>)| errors.is_empty().then_some(source);
    let library: String = helpers
        .iter()
        .zip(&errors)
        .filter_map(is_accepted)
        .cloned()
        .collect();
    let compiler = compiler.with_library("library", &(DECLARATIONS.to_owned() + &library))?;
    let known: Vec<_> = (0..cases.len())
        .filter(|index| errors[*index].is_empty())
        .collect();
    let users: Vec<_> = known
        .iter()
        .map(|index| cases[*index].user(*index))
        .collect();
    let declarations = "#![allow(warnings)]\nuse efekt::effect;\nuse library::*;\n";
    let results = compiler.errors(declarations, &users)?;
    let mut decisions = vec![Decision::Undecided; cases.len()];
    for (index, errors) in known.into_iter().zip(results) {
        let other = errors
            .iter()
            .find(|(_, message)| !is_about_effects(message));
        decisions[index] = match other.or(errors.first()) {
            Some((_, message)) => Decision::Rejected(message.clone()),
            None => Decision::Accepted,
        };
    }
    Ok(decisions)
}

fn decisions(compiler: &Compiler, cases: &[Case]) -> Vec<Decision> {
    in_batches(48, cases, |batch| decide(compiler, batch))
        .unwrap_or_else(|failure| panic!("{failure}"))
}

/// Explains what is wrong with a decision, if anything is.
fn mistake(case: &Case, decision: &Decision) -> Option<String> {
    let problem = match decision {
        Decision::Accepted => format!("accepted, in spite of {:?}", case.violation()?),
        Decision::Rejected(message) if !is_about_effects(message) => message.clone(),
        Decision::Rejected(_) | Decision::Undecided => return None,
    };
    Some(format!("{}{}// {problem}", case.helper(0), case.user(0)))
}

#[test]
fn contracts_that_can_be_violated_are_rejected() {
    let compiler = compiler(env!("CARGO_TARGET_TMPDIR"));
    let settings = || settings(1_000, 10_000, 100_000);
    let cases = search::collect(settings(), Case::draw);
    let decisions = decisions(&compiler, &cases);
    let count = |is_violated: bool, is_counted: fn(&Decision) -> bool| {
        let decisions = cases.iter().zip(&decisions);
        let decisions = decisions.filter(|(case, _)| case.violation().is_some() == is_violated);
        decisions
            .filter(|(_, decision)| is_counted(decision))
            .count()
    };
    let is_accepted = |decision: &Decision| *decision == Decision::Accepted;
    let is_rejected = |decision: &Decision| matches!(decision, Decision::Rejected(message) if is_about_effects(message));
    let is_invalid = |decision: &Decision| matches!(decision, Decision::Rejected(message) if !is_about_effects(message));
    println!(
        "{} programs in two crates; violated: {} rejected, {} accepted; fulfilled: {} accepted, \
         {} rejected; {} undecided; {} invalid",
        cases.len(),
        count(true, is_rejected),
        count(true, is_accepted),
        count(false, is_accepted),
        count(false, is_rejected),
        decisions
            .iter()
            .filter(|decision| **decision == Decision::Undecided)
            .count(),
        decisions
            .iter()
            .filter(|decision| is_invalid(decision))
            .count(),
    );
    let failures = cases
        .iter()
        .zip(&decisions)
        .map(|(case, decision)| mistake(case, decision));
    let failures: Vec<_> = failures.collect();
    let known: Vec<_> = cases.into_iter().zip(failures).collect();
    search::report(settings(), Case::draw, &known, |case| {
        let decisions = self::decisions(&compiler, std::slice::from_ref(case));
        mistake(case, &decisions[0])
    });
}

/// In these programs, every way through a function visits the slice once. If one of them does not, it is the only one.
#[test]
fn a_contract_holds_for_each_way_through_a_function() {
    let compiler = compiler(env!("CARGO_TARGET_TMPDIR"));
    let settings = || settings(400, 4_000, 40_000);
    let violation = |(function, contract): &(Function, Contract)| {
        let mut executions = function.run(None).into_iter();
        executions.find(|execution| !contract.allows(execution))
    };
    let examine = |cases: &[(Function, Contract)]| {
        let sources = cases.iter().enumerate();
        let sources = sources.map(|(index, (function, contract))| {
            function.render(&format!("f{index}"), contract, "")
        });
        let sources: Vec<_> = sources.collect();
        let errors = in_batches(50, &sources, |batch| compiler.errors(DECLARATIONS, batch));
        let errors = errors.unwrap_or_else(|failure| panic!("{failure}"));
        sources.into_iter().zip(errors).collect::<Vec<_>>()
    };
    let mistake = |case: &(Function, Contract), source: &str, errors: &[(_, String)]| {
        let other = errors
            .iter()
            .find(|(_, message)| !is_about_effects(message));
        let problem = match (other, errors) {
            (Some((_, message)), _) => message.clone(),
            (None, []) => format!("accepted, in spite of {:?}", violation(case)?),
            (None, _) => return None,
        };
        Some(format!("{source}// {problem}"))
    };
    let cases = search::collect(settings(), Function::draw_visit);
    let results = examine(&cases);
    let count = |is_violated: bool, is_accepted: bool| {
        let results = cases.iter().zip(&results);
        let results = results.filter(|(case, (_, errors))| {
            violation(case).is_some() == is_violated && errors.is_empty() == is_accepted
        });
        results.count()
    };
    println!(
        "{} functions; violated: {} rejected, {} accepted; fulfilled: {} accepted, {} rejected",
        cases.len(),
        count(true, false),
        count(true, true),
        count(false, true),
        count(false, false),
    );
    let failures = cases.iter().zip(&results);
    let failures = failures.map(|(case, (source, errors))| mistake(case, source, errors));
    let failures: Vec<_> = failures.collect();
    let known: Vec<_> = cases.into_iter().zip(failures).collect();
    search::report(settings(), Function::draw_visit, &known, |case| {
        let (source, errors) = examine(std::slice::from_ref(case)).remove(0);
        mistake(case, &source, &errors)
    });
}

/// The model decides what the other test expects, so it has to agree with programs that run.
#[test]
fn the_model_agrees_with_programs_that_run() {
    let compiler = compiler(env!("CARGO_TARGET_TMPDIR"));
    let mut cases = search::collect(settings(240, 1_000, 4_000), Case::draw);
    let decisions = decisions(&compiler, &cases);
    let mut decisions = decisions.iter();
    cases.retain(|_| decisions.next() == Some(&Decision::Accepted));
    let outputs = in_batches(24, &cases, |batch| {
        let mut source = format!("{DECLARATIONS}{DECIDE}\n{WORLD}mod library {{ use super::*;\n");
        let mut calls = String::new();
        for (index, case) in batch.iter().enumerate() {
            source.push_str(&case.helper(index));
            let _ = write!(
                calls,
                "for first in 0..={LENGTH} {{ for second in 0..={LENGTH} {{ for seed in 0..{SCRIPTS} {{\n\
                 let script = Script {{ seed, position: Cell::new(0), trace: RefCell::default() }};\n\
                 let world = World {{ script }};\n\
                 let numbers = [0; {LENGTH}];\n\
                 let effect = user{index}(&numbers[..first], 0, &numbers[..second]);\n\
                 let run = std::panic::AssertUnwindSafe(|| block_on(effect.run_with(&world)));\n\
                 let ending = match std::panic::catch_unwind(run) {{\n\
                     Ok(Ok(())) => \"Success\", Ok(Err(())) => \"Failure\", Err(_) => \"Panic\",\n\
                 }};\n\
                 println!(\"{index} {{first}} {{second}} {{ending}} {{}}\", world.script.trace.borrow());\n\
                 }} }} }}\n",
            );
        }
        source.push_str("}\n");
        for (index, case) in batch.iter().enumerate() {
            source.push_str(&case.user(index));
        }
        let hook = "std::panic::set_hook(Box::new(|_| {}));\n";
        let output = compiler.run_crate(&format!("{source}fn main() {{\n{hook}{calls}}}\n"))?;
        let of = |index: usize| {
            let prefix = format!("{index} ");
            let lines = output.lines();
            let lines = lines.filter_map(|line| line.strip_prefix(&prefix).map(str::to_owned));
            lines.collect::<Vec<_>>()
        };
        Ok((0..batch.len()).map(of).collect())
    });
    let outputs = outputs.unwrap_or_else(|failure| panic!("{failure}"));
    let mut executions = 0;
    for (case, output) in cases.iter().zip(outputs) {
        let expected = case.user.0.run(Some(&case.helper.0));
        let describe = |execution: &Execution| {
            let Execution {
                lengths: [first, second],
                ending,
                trace,
            } = execution;
            format!("{first} {second} {ending:?} {trace}")
        };
        let expected: Vec<_> = expected.iter().map(describe).collect();
        assert_eq!(output, expected, "{}{}", case.helper(0), case.user(0));
        executions += output.len();
    }
    println!("{} programs, {executions} executions", cases.len());
    assert!(executions > 0);
}

#[test]
fn numbers_are_compared_however_they_are_written() {
    let compiler = compiler(env!("CARGO_TARGET_TMPDIR"));
    let settings = || settings(300, 3_000, 30_000);
    let examine = |cases: &[Statements]| {
        let sources = cases.iter().enumerate();
        let sources = sources.map(|(index, case)| case.render(&format!("f{index}")));
        let sources: Vec<_> = sources.collect();
        let errors = in_batches(50, &sources, |batch| compiler.errors(DECLARATIONS, batch));
        let errors = errors.unwrap_or_else(|failure| panic!("{failure}"));
        let results = cases.iter().zip(&sources).zip(errors);
        let results = results.map(|((case, source), errors)| {
            let is_rejected = errors.iter().any(|(_, message)| is_about_effects(message));
            let is_expected = if case.is_allowed() {
                errors.is_empty()
            } else {
                is_rejected
            };
            (!is_expected).then(|| format!("{source}// the compiler says: {errors:?}"))
        });
        results.collect::<Vec<_>>()
    };
    let cases = search::collect(settings(), Statements::draw);
    let failures = examine(&cases);
    let allowed = cases.iter().filter(|case| case.is_allowed()).count();
    println!("{} numbers, {allowed} of them allowed", cases.len());
    let known: Vec<_> = cases.into_iter().zip(failures).collect();
    search::report(settings(), Statements::draw, &known, |case| {
        examine(std::slice::from_ref(case)).remove(0)
    });
}
