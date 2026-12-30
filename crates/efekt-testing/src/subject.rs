//! Programs with contracts, as most of the tests need them.

use hegel::TestCase;

use crate::Program;
use crate::compiler::{Compiler, Decision, Subject};
use crate::contract::{Bound, Contract};
use crate::interpreter::{Execution, Ignorance, explore, imagine};
use crate::program::{self, Dialect, LABELS};

/// A contract that allows everything.
pub const UNLIMITED: Contract = Contract([Bound::Unlimited; LABELS]);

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
        Self { program, contracts }
    }

    /// Generates a program, and a contract that is usually violated.
    #[must_use]
    pub fn draw(tc: &TestCase, dialect: Dialect) -> Self {
        let program = program::draw(tc, dialect, 3, 2);
        let executions = explore(&program, program.functions.len() - 1);
        let contract = Contract::draw(tc, &program, &executions.all);
        Self::new(program, contract)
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
            (Decision::Accepted, Some(violation)) => {
                format!("accepted, but violated by: {violation}")
            }
            _ => return None,
        };
        Some(format!("{}\n// {reason}", self.source()))
    }
}
