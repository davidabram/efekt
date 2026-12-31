//! Contracts, and whether executions fulfill them.

use hegel::{TestCase, generators as gs};

use crate::Program;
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

/// How a contract is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Notation {
    /// `Read = exactly(1)`, for contracts that make no difference between the outcomes.
    Flat,
    /// `on_ok(..), on_err(..)`
    Split,
    /// Like `Split`, but bounds that are the same for both outcomes come first.
    Mixed,
}

/// The bounds of all labels, for each outcome.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Contract {
    /// The bounds for executions that return a value.
    pub success: [Bound; LABELS],
    /// The bounds for executions that return an error.
    pub failure: [Bound; LABELS],
    /// How the contract is written.
    pub notation: Notation,
}

impl Contract {
    /// A contract that makes no difference between the outcomes.
    #[must_use]
    pub const fn flat(bounds: [Bound; LABELS]) -> Self {
        Self {
            success: bounds,
            failure: bounds,
            notation: Notation::Flat,
        }
    }

    /// Whether an execution fulfills this contract.
    ///
    /// The bounds of an outcome hold for the executions with that outcome. Without an outcome, only the
    /// upper limits hold, and only the greater one of both. This includes what happens before an
    /// execution ends, so that it holds wherever a function is left.
    #[must_use]
    pub fn allows(&self, execution: &Execution) -> bool {
        let is_within = |bounds: &[Bound; LABELS]| {
            let mut counts = bounds.iter().zip(execution.counts());
            counts.all(|(bound, count)| {
                let (least, greatest) = bound.range();
                (least..=greatest).contains(&count)
            })
        };
        let ends_within = match execution.outcome {
            Outcome::Success(_) => is_within(&self.success),
            Outcome::Failure(_) => is_within(&self.failure),
            Outcome::Panic => true,
        };
        ends_within
            && self
                .limits()
                .iter()
                .zip(execution.counts())
                .all(|(limit, count)| count <= *limit)
    }

    /// How often each effect can occur before the outcome is known.
    #[must_use]
    pub fn limits(&self) -> [usize; LABELS] {
        std::array::from_fn(|label| {
            let limit = |bounds: &[Bound; LABELS]| bounds[label].range().1;
            limit(&self.success).max(limit(&self.failure))
        })
    }

    /// The narrowest contract that the executions fulfill, without a difference between the outcomes.
    #[must_use]
    pub fn narrowest(executions: &[Execution]) -> Self {
        Self::flat(ranges(executions).map(narrow))
    }

    /// The narrowest contract that the executions fulfill, for each outcome.
    ///
    /// An outcome that never happens could have any bounds. It gets the number of effects that are
    /// possible anyway, because the compiler cannot always tell that the outcome never happens.
    #[must_use]
    pub fn narrowest_by_outcome(executions: &[Execution], notation: Notation) -> Self {
        let [success, failure] = [true, false].map(|is_success| {
            let matching = with_outcome(executions, is_success);
            if matching.is_empty() {
                ranges(executions).map(|(_, greatest)| narrow((0, greatest)))
            } else {
                ranges(&matching).map(narrow)
            }
        });
        Self {
            success,
            failure,
            notation,
        }
    }

    /// The same bounds, each for the other outcome.
    #[must_use]
    pub const fn exchanged(self) -> Self {
        Self {
            success: self.failure,
            failure: self.success,
            notation: self.notation,
        }
    }

    /// Generates a contract, which one of the executions usually violates as narrowly as possible.
    ///
    /// Only one label has a bound, which is one that the program mentions. The others are unlimited, so
    /// that they give the compiler no other reason to reject the program.
    #[must_use]
    pub fn draw(tc: &TestCase, program: &Program, executions: &[Execution]) -> Self {
        let label = draw_label(tc, program);
        let mut bounds = [Bound::Unlimited; LABELS];
        bounds[label] = draw_bound(tc, ranges(executions)[label]);
        Self::flat(bounds)
    }

    /// Generates a contract with different bounds for the outcomes.
    ///
    /// Usually, only one outcome has a bound. Sometimes the contract is right, and has no other one that
    /// is narrower.
    #[must_use]
    pub fn draw_by_outcome(
        tc: &TestCase,
        program: &Program,
        executions: &[Execution],
        notation: Notation,
    ) -> Self {
        let choice = number(tc, 15);
        if choice < 5 {
            return Self::narrowest_by_outcome(executions, notation);
        }
        let label = draw_label(tc, program);
        let mut contract = Self {
            notation,
            ..Self::flat([Bound::Unlimited; LABELS])
        };
        if choice % 3 != 1 {
            let range = ranges(&with_outcome(executions, true))[label];
            contract.success[label] = draw_bound(tc, range);
        }
        if choice % 3 != 2 {
            let range = ranges(&with_outcome(executions, false))[label];
            contract.failure[label] = draw_bound(tc, range);
        }
        contract
    }
}

fn number(tc: &TestCase, greatest: usize) -> usize {
    tc.draw_silent(gs::integers::<usize>().min_value(0).max_value(greatest))
}

/// Generates a label that the program mentions, if there is one.
fn draw_label(tc: &TestCase, program: &Program) -> usize {
    let labels = program.labels();
    match labels.len() {
        0 => number(tc, LABELS - 1),
        length => labels[number(tc, length - 1)],
    }
}

/// Generates a bound that is usually too narrow by one for this range.
fn draw_bound(tc: &TestCase, (least, greatest): (usize, usize)) -> Bound {
    let near = |value: usize| (value + number(tc, 2)).saturating_sub(1);
    match number(tc, 9) {
        0..=2 => Bound::AtMost(greatest.saturating_sub(1)),
        3..=5 => Bound::AtLeast(least + 1),
        6 => Bound::Exactly(near(least)),
        7 => Bound::Exactly(near(greatest)),
        8 => {
            let least = near(least);
            Bound::Between(least, near(greatest).max(least))
        }
        _ => Bound::Undeclared,
    }
}

/// The narrowest bound for a range.
fn narrow((least, greatest): (usize, usize)) -> Bound {
    match (least, greatest) {
        (0, 0) => Bound::Undeclared,
        (0, _) => Bound::AtMost(greatest),
        _ if least == greatest => Bound::Exactly(least),
        _ => Bound::Between(least, greatest),
    }
}

/// The executions that return a value, or those that return an error.
fn with_outcome(executions: &[Execution], is_success: bool) -> Vec<Execution> {
    let matching = executions
        .iter()
        .filter(|execution| match execution.outcome {
            Outcome::Success(_) => is_success,
            Outcome::Failure(_) => !is_success,
            Outcome::Panic => false,
        });
    matching.cloned().collect()
}

impl Contract {
    /// The bounds as `#[effects]` states them.
    #[must_use]
    pub fn entries(&self) -> Vec<String> {
        let Self {
            success,
            failure,
            notation,
        } = self;
        if success == failure && *notation == Notation::Flat {
            return entries(success, |_| true);
        }
        let is_shared =
            |label: usize| *notation != Notation::Split && success[label] == failure[label];
        let part = |name, bounds| {
            let entries = entries(bounds, |label| !is_shared(label));
            format!("{name}({})", entries.join(", "))
        };
        let mut entries = entries(success, is_shared);
        entries.extend([part("on_ok", success), part("on_err", failure)]);
        entries
    }
}

/// The bounds of some labels, as `#[effects]` states them.
fn entries(bounds: &[Bound; LABELS], is_included: impl Fn(usize) -> bool) -> Vec<String> {
    let bounds = bounds.iter().enumerate();
    let entries = bounds.filter(|(label, _)| is_included(*label));
    let entries = entries.filter_map(|(label, bound)| {
        let bound = match bound {
            Bound::Undeclared => return None,
            Bound::Exactly(number) => format!("exactly({number})"),
            Bound::AtMost(number) => format!("at_most({number})"),
            Bound::AtLeast(number) => format!("at_least({number})"),
            Bound::Between(least, greatest) => format!("between({least}, {greatest})"),
            Bound::Unlimited => "unlimited".to_owned(),
        };
        Some(format!("{} = {bound}", LABEL_NAMES[label]))
    });
    entries.collect()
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
