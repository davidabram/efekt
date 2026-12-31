//! Programs with contracts, as most of the tests need them.

use hegel::{TestCase, generators as gs};

use crate::Program;
use crate::compiler::{Compiler, Decision, Subject};
use crate::contract::{Bound, Contract, Notation};
use crate::interpreter::{Execution, Ignorance, explore, imagine};
use crate::precision::is_expected;
use crate::program::{self, Dialect, LABELS};

/// A contract that allows everything.
pub const UNLIMITED: Contract = Contract::flat([Bound::Unlimited; LABELS]);

/// Creates a compiler for the tests of this process.
///
/// # Panics
///
/// Panics if `efekt` does not compile.
#[must_use]
pub fn compiler(directory: &str) -> Compiler {
    Compiler::new(directory).unwrap_or_else(|failure| panic!("{failure}"))
}

impl Subject {
    /// Adds contracts that are never too narrow for the functions before the last one.
    #[must_use]
    pub fn new(program: Program, contract: Contract) -> Self {
        Self::with_notation(program, contract, |_| Notation::Flat)
    }

    /// Like [`new`](Self::new), but writes the contract of each other function in a certain way.
    #[must_use]
    pub fn with_notation(
        program: Program,
        contract: Contract,
        notation: impl Fn(usize) -> Notation,
    ) -> Self {
        let helpers = 0..program.functions.len() - 1;
        let helpers = helpers.map(|function| {
            let executions = explore(&program, function);
            match notation(function) {
                _ if !executions.is_exhaustive => UNLIMITED,
                Notation::Flat => Contract::narrowest(&executions.all),
                notation => Contract::narrowest_by_outcome(&executions.all, notation),
            }
        });
        let contracts = helpers.chain([contract]).collect();
        Self { program, contracts }
    }

    /// Generates a program, and a contract that is usually violated.
    ///
    /// If the dialect has outcomes, most contracts depend on them. If it has variables, some contracts
    /// are right except that they confuse the two outcomes.
    #[must_use]
    pub fn draw(tc: &TestCase, dialect: Dialect) -> Self {
        let program = program::draw(tc, dialect, 3, 2);
        let executions = explore(&program, program.functions.len() - 1);
        if !dialect.has_outcomes() {
            let contract = Contract::draw(tc, &program, &executions.all);
            return Self::new(program, contract);
        }
        let notations = [
            Notation::Split,
            Notation::Mixed,
            Notation::Split,
            Notation::Flat,
        ];
        let last = notations.len() - 1;
        let draw = || {
            let index = gs::integers::<usize>().min_value(0).max_value(last);
            notations[tc.draw_silent(index)]
        };
        let is_exchanged = matches!(dialect, Dialect::Locals(_))
            && tc.draw_silent(gs::integers::<u8>().min_value(0).max_value(7)) == 7;
        let contract = match draw() {
            Notation::Flat => Contract::draw(tc, &program, &executions.all),
            notation if is_exchanged => {
                Contract::narrowest_by_outcome(&executions.all, notation).exchanged()
            }
            notation => Contract::draw_by_outcome(tc, &program, &executions.all, notation),
        };
        let helpers: Vec<_> = program.functions.iter().map(|_| draw()).collect();
        Self::with_notation(program, contract, |function| helpers[function])
    }

    /// An execution of the last function that violates its contract.
    #[must_use]
    pub fn violation(&self) -> Option<String> {
        let last = self.program.functions.len() - 1;
        let is_violation = |execution: &Execution| !self.contracts[last].allows(execution);
        let executions = explore(&self.program, last);
        let violation = executions.all.into_iter().find(is_violation);
        let violation = violation.or_else(|| {
            let mut others = imagine(&self.program, &self.contracts, Ignorance::default());
            (!executions.is_exhaustive).then(|| others.find(is_violation))?
        });
        violation.as_ref().map(Execution::describe)
    }

    /// What is wrong with a decision of the compiler about this program.
    #[must_use]
    pub fn mistake(&self, decision: &Decision) -> Option<String> {
        let reason = match (decision, self.violation()) {
            (Decision::Invalid(message), _) => format!("invalid program: {message}"),
            (Decision::Rejected(message) | Decision::Undecided(message), _)
                if !is_expected(message) =>
            {
                format!("the generated code does not compile: {message}")
            }
            (Decision::Accepted, Some(violation)) => {
                format!("accepted, but violated by: {violation}")
            }
            _ => return None,
        };
        Some(format!("{}\n// {reason}", self.source()))
    }
}
