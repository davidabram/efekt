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
    /// What another function does beyond its contract, for example that it always fails.
    Calls,
    /// More than one of these.
    Several,
    /// The order of the operands of a compound assignment.
    Order,
    /// What a macro expands to.
    Macros,
    /// None of these, in a program with a loop. The compiler does not follow the jumps in it exactly.
    LoopBody,
    /// None of these. The compiler could be more precise.
    Unknown,
}

/// The number of executions that are imagined for each kind of ignorance.
const ATTEMPTS: u64 = 1_000;

/// The number of decisions in an imagined execution.
const LENGTH: usize = 64;

/// Explains why the compiler rejects a correct contract with this message.
#[must_use]
pub fn cause(subject: &Subject, message: &str) -> Cause {
    if message.contains("cannot establish the order of effects") {
        return Cause::Order;
    }
    let is_about_effects = ["effect budget", "effect count", "undeclared effect"]
        .iter()
        .any(|reason| message.contains(reason));
    if !is_about_effects {
        return Cause::Macros;
    }
    let ignorance = |loops, conditions, calls| Ignorance {
        calls,
        conditions,
        loops,
    };
    let candidates = [
        (Cause::Loops, ignorance(true, false, false)),
        (Cause::Conditions, ignorance(false, true, false)),
        (Cause::Calls, ignorance(false, false, true)),
        (Cause::Several, ignorance(false, true, true)),
        (Cause::Several, ignorance(true, true, false)),
        (Cause::Several, ignorance(true, true, true)),
    ];
    let mut candidates = candidates.into_iter();
    let cause = candidates.find(|(_, ignorance)| is_violated(subject, *ignorance));
    match cause {
        Some((cause, _)) => cause,
        None if has_loop(subject) => Cause::LoopBody,
        None => Cause::Unknown,
    }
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
    let mut random = Random(1);
    (0..ATTEMPTS).any(|attempt| {
        let likelihood = [32, 128, 224][(attempt % 3) as usize];
        let script: [bool; LENGTH] = std::array::from_fn(|_| random.next() % 256 < likelihood);
        !contract.allows(&imagine(program, contracts, ignorance, &script))
    })
}

/// A sequence of numbers that is always the same.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mixed = (self.0 ^ (self.0 >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed ^ (mixed >> 27)
    }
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
    /// A number that identifies the programs and their contracts.
    pub digest: u64,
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
        let mut report = Self {
            digest: 0xcbf2_9ce4_8422_2325,
            ..Self::default()
        };
        let results = checked.iter().zip(results);
        for ((subject, decision), (executions, is_exhaustive, is_violated, cause)) in results {
            for byte in subject.source().bytes() {
                report.digest = (report.digest ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
            }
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
            digest,
            unexplained,
        } = self;
        let percent = |thousandths: usize| format!("{}.{} %", thousandths / 10, thousandths % 10);
        let share = |[accepted, rejected]: &[usize; 2]| {
            percent(accepted * 1000 / (accepted + rejected).max(1))
        };
        writeln!(formatter, "digest of the programs: {digest:016x}")?;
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
