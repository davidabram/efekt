//! Contracts, and whether executions fulfill them.

use std::fmt::{self, Display, Formatter};

use hegel::{TestCase, generators as gs};

use crate::interpreter::{Execution, Outcome};
use crate::program::{LABEL_NAMES, LABELS};

/// How often an effect is declared to occur.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bound {
    /// The contract does not list the effect.
    Undeclared,
    /// `exactly(N)`
    Exactly(usize),
    /// `at_most(N)`
    AtMost(usize),
    /// `at_least(N)`
    AtLeast(usize),
    /// `between(M, N)`
    Between(usize, usize),
    /// `unlimited`
    Unlimited,
}

impl Bound {
    /// The least and the greatest number of occurrences.
    #[must_use]
    pub fn range(self) -> (usize, usize) {
        match self {
            Self::Undeclared => (0, 0),
            Self::Exactly(number) => (number, number),
            Self::AtMost(greatest) => (0, greatest),
            Self::AtLeast(least) => (least, usize::MAX),
            Self::Between(least, greatest) => (least, greatest),
            Self::Unlimited => (0, usize::MAX),
        }
    }
}

/// The bounds of all labels.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Contract(pub [Bound; LABELS]);

impl Contract {
    /// Whether an execution fulfills this contract.
    ///
    /// The upper limits always hold, and the lower ones only if the function returns.
    #[must_use]
    pub fn allows(&self, execution: &Execution) -> bool {
        let returns = execution.outcome != Outcome::Panic;
        self.0.iter().zip(execution.counts()).all(|(bound, count)| {
            let (least, greatest) = bound.range();
            count <= greatest && (count >= least || !returns)
        })
    }

    /// The narrowest contract that the executions fulfill.
    #[must_use]
    pub fn narrowest(executions: &[Execution]) -> Self {
        Self(
            ranges(executions).map(|(least, greatest)| match (least, greatest) {
                (0, 0) => Bound::Undeclared,
                (0, _) => Bound::AtMost(greatest),
                _ if least == greatest => Bound::Exactly(least),
                _ => Bound::Between(least, greatest),
            }),
        )
    }

    /// Generates a contract, which one of the executions usually violates as narrowly as possible.
    ///
    /// Only one label has a bound. The others are unlimited, so that they give the compiler no other
    /// reason to reject the program.
    #[must_use]
    pub fn draw(tc: &TestCase, executions: &[Execution]) -> Self {
        let number = |greatest: usize| {
            tc.draw_silent(gs::integers::<usize>().min_value(0).max_value(greatest))
        };
        let ranges = ranges(executions);
        let occurring: Vec<_> = (0..LABELS).filter(|label| ranges[*label].1 > 0).collect();
        let label = match occurring.len() {
            0 => number(LABELS - 1),
            length => occurring[number(length - 1)],
        };
        let (least, greatest) = ranges[label];
        let near = |value: usize| (value + number(2)).saturating_sub(1);
        let mut bounds = [Bound::Unlimited; LABELS];
        bounds[label] = match number(9) {
            0..=2 => Bound::AtMost(greatest.saturating_sub(1)),
            3..=5 => Bound::AtLeast(least + 1),
            6 => Bound::Exactly(near(least)),
            7 => Bound::Exactly(near(greatest)),
            8 => {
                let least = near(least);
                Bound::Between(least, near(greatest).max(least))
            }
            _ => Bound::Undeclared,
        };
        Self(bounds)
    }
}

impl Display for Contract {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        let mut separator = "";
        for (name, bound) in LABEL_NAMES.iter().zip(self.0) {
            let bound = match bound {
                Bound::Undeclared => continue,
                Bound::Exactly(number) => format!("exactly({number})"),
                Bound::AtMost(number) => format!("at_most({number})"),
                Bound::AtLeast(number) => format!("at_least({number})"),
                Bound::Between(least, greatest) => format!("between({least}, {greatest})"),
                Bound::Unlimited => "unlimited".to_owned(),
            };
            write!(formatter, "{separator}{name} = {bound}")?;
            separator = ", ";
        }
        Ok(())
    }
}

/// The least number of each effect in executions that return, and the greatest number in all of them.
fn ranges(executions: &[Execution]) -> [(usize, usize); LABELS] {
    std::array::from_fn(|label| {
        let counts = executions.iter().map(|execution| execution.counts()[label]);
        let returning = executions
            .iter()
            .filter(|execution| execution.outcome != Outcome::Panic);
        let least = returning.map(|execution| execution.counts()[label]).min();
        (least.unwrap_or(0), counts.max().unwrap_or(0))
    })
}
