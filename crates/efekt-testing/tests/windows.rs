//! Compares contracts with `min`, `saturating_sub` and constants with what programs do for different lengths.

use efekt_testing::compiler::{Compiler, Failure, in_batches};
use efekt_testing::precision::is_about_effects;
use efekt_testing::profile::settings;
use efekt_testing::search;
use efekt_testing::slices::DECLARATIONS;
use efekt_testing::subject::compiler;
use efekt_testing::windows::{Contract, Execution, Function, IMPORTS, constants};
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
        let contract = Contract::draw(tc, &helper, None);
        let user = Function::draw(tc, true);
        let other = Contract::draw(tc, &user, Some(&contract));
        Self {
            helper: (helper, contract),
            user: (user, other),
        }
    }

    fn helper(&self, index: usize) -> String {
        let (function, contract) = &self.helper;
        function.render(&format!("helper{index}"), contract, "")
    }

    fn user(&self, index: usize) -> String {
        let (function, contract) = &self.user;
        let helper = format!("library::helper{index}");
        function.render(&format!("user{index}"), contract, &helper)
    }
}

/// An execution that the contract does not allow.
fn violation(
    (function, contract): &(Function, Contract),
    helper: Option<&Function>,
) -> Option<Execution> {
    let mut executions = function.run(helper).into_iter();
    executions.find(|execution| !contract.allows(execution))
}

/// What the compiler says about a function.
#[derive(Clone, Debug)]
enum Decision {
    Accepted,
    Rejected(String),
    /// The contract of the function in the other crate was already rejected.
    Undecided,
}

impl Decision {
    fn of(errors: &[(usize, String)]) -> Self {
        first_error(errors).map_or(Self::Accepted, Self::Rejected)
    }
}

#[derive(Clone, Debug)]
struct Examined {
    source: String,
    violation: Option<Execution>,
    decision: Decision,
}

impl Examined {
    /// Explains what is wrong with the decision, if anything is.
    fn mistake(&self) -> Option<String> {
        let problem = match (&self.decision, &self.violation) {
            (Decision::Accepted, Some(violation)) => {
                format!("accepted, in spite of {violation:?}")
            }
            (Decision::Rejected(message), _) if !is_about_effects(message) => message.clone(),
            _ => return None,
        };
        Some(format!("{}// {problem}", self.source))
    }
}

/// The first error that is not about a contract, or else the first one.
fn first_error(errors: &[(usize, String)]) -> Option<String> {
    let mut messages = errors.iter().map(|(_, message)| message);
    let other = messages.clone().find(|message| !is_about_effects(message));
    other.or_else(|| messages.next()).cloned()
}

/// Compiles the first functions as a library, and the others as crates that use it.
fn decide(compiler: &Compiler, cases: &[Case]) -> Result<Vec<[Examined; 2]>, Failure> {
    let declarations = format!("{DECLARATIONS}{}{IMPORTS}", constants());
    let helpers = cases.iter().enumerate();
    let helpers: Vec<_> = helpers.map(|(index, case)| case.helper(index)).collect();
    let errors = compiler.errors(&declarations, &helpers)?;
    let accepted = helpers.iter().zip(&errors);
    let accepted = accepted.filter(|(_, errors)| errors.is_empty());
    let library: String = accepted.map(|(source, _)| source.as_str()).collect();
    let compiler = compiler.with_library("library", &(declarations + &library))?;
    let (known, users): (Vec<_>, Vec<_>) = cases
        .iter()
        .enumerate()
        .filter(|(index, _)| errors[*index].is_empty())
        .map(|(index, case)| (index, case.user(index)))
        .unzip();
    let declarations =
        format!("#![allow(warnings)]\nuse efekt::effect;\nuse library::*;\n{IMPORTS}");
    let mut results = vec![Decision::Undecided; cases.len()];
    for (index, errors) in known
        .into_iter()
        .zip(compiler.errors(&declarations, &users)?)
    {
        results[index] = Decision::of(&errors);
    }
    let cases = cases
        .iter()
        .zip(helpers)
        .zip(errors)
        .zip(results)
        .enumerate();
    let decisions = cases.map(|(index, (((case, source), errors), decision))| {
        let user = source.clone() + &case.user(index);
        let helper = Examined {
            source,
            violation: violation(&case.helper, None),
            decision: Decision::of(&errors),
        };
        let user = Examined {
            source: user,
            violation: violation(&case.user, Some(&case.helper.0)),
            decision,
        };
        [helper, user]
    });
    Ok(decisions.collect())
}

fn decisions(compiler: &Compiler, cases: &[Case]) -> Vec<[Examined; 2]> {
    in_batches(48, cases, |batch| decide(compiler, batch))
        .unwrap_or_else(|failure| panic!("{failure}"))
}

#[test]
fn windows_that_can_violate_a_contract_are_rejected() {
    let compiler = compiler(env!("CARGO_TARGET_TMPDIR"));
    let settings = || settings(1_000, 10_000, 100_000);
    let cases = search::collect(settings(), Case::draw);
    let decisions = decisions(&compiler, &cases);
    for (position, crates) in ["library", "user"].into_iter().enumerate() {
        let count = |is_violated: bool, is_counted: fn(&Decision) -> bool| {
            let results = decisions.iter().map(|results| &results[position]);
            let results = results.filter(|result| result.violation.is_some() == is_violated);
            results
                .filter(|result| is_counted(&result.decision))
                .count()
        };
        let is_accepted = |decision: &Decision| matches!(decision, Decision::Accepted);
        let is_rejected = |decision: &Decision| matches!(decision, Decision::Rejected(_));
        let is_undecided = |decision: &Decision| matches!(decision, Decision::Undecided);
        println!(
            "{} functions of the {crates}; violated: {} rejected, {} accepted; fulfilled: {} accepted, \
             {} rejected; {} undecided",
            cases.len(),
            count(true, is_rejected),
            count(true, is_accepted),
            count(false, is_accepted),
            count(false, is_rejected),
            count(true, is_undecided) + count(false, is_undecided),
        );
    }
    let failures = decisions
        .iter()
        .map(|decisions| decisions.iter().find_map(Examined::mistake));
    let known: Vec<_> = cases.into_iter().zip(failures).collect();
    search::report(settings(), Case::draw, &known, |case| {
        let decisions = self::decisions(&compiler, std::slice::from_ref(case));
        decisions[0].iter().find_map(Examined::mistake)
    });
}
