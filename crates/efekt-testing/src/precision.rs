//! How many correct contracts the compiler accepts, and why it rejects the others.
//!
//! The compiler does not know everything that the interpreter knows, so it has to reject some correct
//! contracts. [`cause`] finds out which knowledge is missing: it imagines executions in which the
//! unknown parts behave differently, until one of them violates the contract.

use std::collections::BTreeMap;
use std::fmt;

use crate::compiler::{Decision, Failure, Subject, in_batches};
use crate::interpreter::{Ignorance, explore, imagine};
use crate::program::Expression;

/// What the compiler lacks to accept a correct contract.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Cause {
    /// The number of iterations of a `for`.
    Loops,
    /// That a condition always has the same result, or the same one as another condition.
    Conditions,
    /// What an operation does beyond its contract, for example that it never fails.
    Calls,
    /// More than one of these.
    Several,
    /// The order of the operands of a compound assignment.
    Order,
    /// What a macro expands to.
    Macros,
    /// Which outcome a result has that is stored, changed or written in an unusual way.
    Outcomes,
    /// That a name like `Ok` belongs to something else.
    Names,
    /// None of these, in a program with a loop. The compiler does not follow the jumps in it exactly.
    LoopBody,
    /// None of these. The compiler could be more precise.
    Unknown,
}

/// Explains why the compiler rejects a correct contract with this message.
#[must_use]
pub fn cause(subject: &Subject, message: &str) -> Cause {
    if message.contains("cannot establish the order of effects") {
        return Cause::Order;
    }
    if is_about_names(message) {
        return Cause::Names;
    }
    if !is_about_effects(message) {
        return Cause::Macros;
    }
    let ends = if subject.program.all_results().is_empty() {
        16
    } else {
        32
    };
    let mut combinations: Vec<u32> = (1..ends).collect();
    combinations.sort_by_key(|combination| combination.count_ones());
    let combination = combinations.into_iter().find(|combination| {
        let ignorance = Ignorance {
            loops: combination & 1 != 0,
            conditions: combination & 2 != 0,
            calls: combination & 4 != 0,
            orders: combination & 8 != 0,
            outcomes: combination & 16 != 0,
        };
        is_violated(subject, ignorance)
    });
    match combination {
        Some(1) => Cause::Loops,
        Some(2) => Cause::Conditions,
        Some(4) => Cause::Calls,
        Some(8) => Cause::Order,
        Some(16) => Cause::Outcomes,
        Some(_) => Cause::Several,
        None if has_loop(subject) => Cause::LoopBody,
        None => Cause::Unknown,
    }
}

/// Whether the compiler rejects a name that refers to something else than it seems.
///
/// Only functions whose contracts depend on the outcome, or in which an outcome decides about effects, rely
/// on names.
#[must_use]
pub fn is_about_names(message: &str) -> bool {
    let reasons = [
        "is not the variant of",
        "cannot shadow constants",
        "cannot tell which variable",
    ];
    reasons.iter().any(|reason| message.contains(reason))
}

/// Whether the compiler rejects a use of a macro that `#[effect]` documents as unsupported.
///
/// The arguments of a macro are in a closure, which other jumps cannot leave.
#[must_use]
pub fn is_about_macros(message: &str) -> bool {
    let reasons = [
        "in a guard; use an",
        "cannot track this within a macro",
        "expected `Contained<_>`",
        "can only be used in a closure",
        "is only allowed inside `async`",
        "inside of a closure",
        "unreachable label",
    ];
    reasons.iter().any(|reason| message.contains(reason))
}

/// Whether the message is one of those that `#[effect]` is supposed to cause.
///
/// If it is another one, the code that the macro generates does not compile.
#[must_use]
pub fn is_expected(message: &str) -> bool {
    let is_about_order = message.contains("cannot establish the order of effects");
    is_about_order
        || is_about_effects(message)
        || is_about_names(message)
        || is_about_macros(message)
}

/// Whether the compiler rejects a contract, and not something else.
#[must_use]
pub fn is_about_effects(message: &str) -> bool {
    let reasons = [
        "effect budget exceeded",
        "finite effect bound",
        "effect count mismatch",
        "undeclared effect",
        "cannot tell which slices",
    ];
    reasons.iter().any(|reason| message.contains(reason))
}

fn has_loop(subject: &Subject) -> bool {
    let mut has_loop = false;
    subject.program.clone().visit(&mut |expression| {
        has_loop |= matches!(
            expression,
            Expression::Loop(..)
                | Expression::While(..)
                | Expression::For(..)
                | Expression::Range(..)
                | Expression::Repeat(..)
                | Expression::Until(..)
        );
    });
    has_loop
}

/// Whether someone who does not know everything can imagine an execution that violates the contract.
fn is_violated(subject: &Subject, ignorance: Ignorance) -> bool {
    let Subject { program, contracts } = subject;
    let contract = &contracts[contracts.len() - 1];
    imagine(program, contracts, ignorance).any(|execution| !contract.allows(&execution))
}

/// A number that identifies programs and their contracts, whatever the compiler decides about them.
///
/// Decisions of different versions can be compared only if this number is the same.
#[must_use]
pub fn digest(subjects: &[Subject]) -> u64 {
    let sources = subjects.iter().map(Subject::source);
    sources.fold(0xcbf2_9ce4_8422_2325, |digest, source| {
        source.bytes().fold(digest, |digest, byte| {
            (digest ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        })
    })
}

/// What the compiler has decided about many programs.
#[derive(Debug, Default)]
pub struct Report {
    /// The number of executions of all programs.
    pub executions: usize,
    /// The programs with a contract that an execution violates, and which the compiler rejects.
    pub violated: usize,
    /// The programs with a contract that an execution violates, but which the compiler accepts.
    pub mistakes: usize,
    /// The programs with a correct contract, first those that the compiler accepts. Every execution of
    /// these programs has been tried.
    pub confirmed: [usize; 2],
    /// The same for programs that have more executions than those that were tried.
    pub sampled: [usize; 2],
    /// Why the compiler rejects correct contracts.
    pub causes: BTreeMap<Cause, usize>,
    /// The programs in which only the contract of another function is rejected.
    pub undecided: BTreeMap<Cause, usize>,
    /// The programs that do not compile for another reason.
    pub invalid: usize,
    /// The first programs that are rejected without a known cause.
    pub unexplained: Vec<String>,
}

impl Report {
    /// Summarizes what the compiler has decided.
    ///
    /// # Errors
    ///
    /// Never fails.
    pub fn new(checked: &[(Subject, Decision)]) -> Result<Self, Failure> {
        let results = in_batches(100, checked, |checked| {
            let results = checked.iter().map(|(subject, decision)| {
                let executions = explore(&subject.program, subject.program.functions.len() - 1);
                let is_violated = subject.violation().is_some();
                let cause = match decision {
                    Decision::Rejected(message) if !is_violated => Some(cause(subject, message)),
                    Decision::Undecided(message) => Some(cause(subject, message)),
                    _ => None,
                };
                (
                    executions.all.len(),
                    executions.is_exhaustive,
                    is_violated,
                    cause,
                )
            });
            Ok(results.collect())
        })?;
        let mut report = Self::default();
        let results = checked.iter().zip(results);
        for ((subject, decision), (executions, is_exhaustive, is_violated, cause)) in results {
            report.executions += executions;
            let fulfilled = if is_exhaustive {
                &mut report.confirmed
            } else {
                &mut report.sampled
            };
            match (decision, is_violated) {
                (Decision::Invalid(_), _) => report.invalid += 1,
                (Decision::Undecided(_), _) => {
                    let cause = cause.unwrap_or(Cause::Unknown);
                    *report.undecided.entry(cause).or_default() += 1;
                }
                (Decision::Rejected(_), true) => report.violated += 1,
                (Decision::Accepted, true) => report.mistakes += 1,
                (Decision::Accepted, false) => fulfilled[0] += 1,
                (Decision::Rejected(message), false) => {
                    fulfilled[1] += 1;
                    let cause = cause.unwrap_or(Cause::Unknown);
                    *report.causes.entry(cause).or_default() += 1;
                    let is_explained = !matches!(cause, Cause::LoopBody | Cause::Unknown);
                    if !is_explained && report.unexplained.len() < 3 {
                        let source = subject.source();
                        report.unexplained.push(format!("{source}// {message}"));
                    }
                }
            }
        }
        Ok(report)
    }

    /// The share of correct contracts that the compiler accepts, as a number of thousandths.
    #[must_use]
    pub fn acceptance(&self) -> usize {
        let accepted = self.confirmed[0] + self.sampled[0];
        let rejected = self.confirmed[1] + self.sampled[1];
        accepted * 1000 / (accepted + rejected).max(1)
    }
}

impl fmt::Display for Report {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self {
            executions,
            violated,
            mistakes,
            confirmed,
            sampled,
            causes,
            undecided,
            invalid,
            unexplained,
        } = self;
        let percent = |thousandths: usize| format!("{}.{} %", thousandths / 10, thousandths % 10);
        let share = |[accepted, rejected]: &[usize; 2]| {
            percent(accepted * 1000 / (accepted + rejected).max(1))
        };
        writeln!(formatter, "executions: {executions}")?;
        writeln!(formatter, "violated contracts, rejected: {violated}")?;
        writeln!(formatter, "violated contracts, ACCEPTED: {mistakes}")?;
        for (name, counts) in [("every execution tried", confirmed), ("a sample", sampled)] {
            let [accepted, rejected] = counts;
            let share = share(counts);
            writeln!(
                formatter,
                "correct contracts ({name}), accepted: {accepted}, rejected: {rejected}, {share}"
            )?;
        }
        let acceptance = percent(self.acceptance());
        writeln!(formatter, "correct contracts, accepted: {acceptance}")?;
        writeln!(
            formatter,
            "correct contracts, rejected because of: {causes:?}"
        )?;
        writeln!(formatter, "undecided because of: {undecided:?}")?;
        writeln!(formatter, "invalid programs: {invalid}")?;
        for program in unexplained {
            writeln!(formatter, "without a known cause:\n{program}")?;
        }
        Ok(())
    }
}
