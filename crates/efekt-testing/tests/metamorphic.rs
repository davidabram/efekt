//! Changes programs in ways that must not change the decision of the compiler.

use efekt_testing::Program;
use efekt_testing::compiler::{Compiler, Decision, Subject};
use efekt_testing::contract::{Bound, Contract, Notation};
use efekt_testing::interpreter::explore;
use efekt_testing::precision::is_about_names;
use efekt_testing::profile::settings;
use efekt_testing::program::{
    Arm, Dialect, Expression, Fallible, Handling, Label, OPERATIONS, Part, Pattern, Spelled,
    Wrapper,
};
use efekt_testing::search;
use efekt_testing::subject::compiler;
use efekt_testing::unroll::unroll;
use hegel::{TestCase, generators as gs};

/// A change of a program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Change {
    /// Puts every expression into another one that has the same value and effects.
    Wrap(Wrapper),
    /// Puts every expression into a block.
    Block,
    /// Exchanges the names of the labels.
    Rename,
    /// Writes no label as a raw identifier, although a scope and its `break` can differ in that.
    Unraw,
    /// Lists services and effects in the other order.
    Reverse,
    /// Exchanges the branches of every `if`.
    Exchange,
    /// Writes the iterations of every `for` one after the other. The compiler knows more about them
    /// if it cannot count the iterations of the loop.
    Unroll,
    /// Adds statements that do not exist in the compiled program.
    Disabled(usize),
    /// Allows the last function one effect more and one less. For the others, this would also add
    /// effects to the functions that call them.
    Weaken,
    /// Writes the bounds of every contract for each outcome, even if both are the same. The compiler
    /// then relies on the names of variants, so it knows more about the function.
    Split,
    /// Puts every result that a function returns into a block.
    Enclose,
    /// Takes every result that a function returns apart, and puts it together again.
    Rebuild,
}

const CHANGES: [Change; 18] = [
    Change::Wrap(Wrapper::Parentheses),
    Change::Wrap(Wrapper::Negation),
    Change::Wrap(Wrapper::Cast),
    Change::Wrap(Wrapper::Reference),
    Change::Wrap(Wrapper::Field),
    Change::Wrap(Wrapper::Element),
    Change::Wrap(Wrapper::Repetition),
    Change::Wrap(Wrapper::Binding),
    Change::Block,
    Change::Rename,
    Change::Unraw,
    Change::Reverse,
    Change::Exchange,
    Change::Disabled(1),
    Change::Disabled(3),
    Change::Weaken,
    Change::Unroll,
    Change::Unroll,
];

/// The changes of programs whose contracts depend on the outcome.
const OUTCOME_CHANGES: [Change; 14] = [
    Change::Wrap(Wrapper::Parentheses),
    Change::Wrap(Wrapper::Binding),
    Change::Block,
    Change::Rename,
    Change::Reverse,
    Change::Exchange,
    Change::Disabled(1),
    Change::Weaken,
    Change::Split,
    Change::Split,
    Change::Enclose,
    Change::Enclose,
    Change::Rebuild,
    Change::Rebuild,
];

fn relabel(expression: &mut Expression, change: impl Fn(&mut Label)) {
    match expression {
        Expression::Block(Some(label), ..)
        | Expression::Loop(Some(label), _)
        | Expression::While(Some(label), ..)
        | Expression::For(Some(label), ..)
        | Expression::Range(Some(label), ..)
        | Expression::Repeat(Some(label), ..)
        | Expression::Until(Some(label), ..)
        | Expression::Break(Some(label), _)
        | Expression::Continue(Some(label)) => change(label),
        _ => {}
    }
}

/// Whether an expression can be where a `Result` is expected, although other expressions are numbers.
fn never_has_value(expression: &Expression) -> bool {
    match expression {
        Expression::Break(..)
        | Expression::Continue(_)
        | Expression::Exit(_)
        | Expression::Panic => true,
        Expression::Block(None, _, value) | Expression::Wrap(_, value) => never_has_value(value),
        _ => false,
    }
}

impl Change {
    fn apply(self, subject: &Subject) -> Subject {
        let mut subject = subject.clone();
        let Subject { program, contracts } = &mut subject;
        let take = |expression: &mut Expression| {
            Box::new(std::mem::replace(expression, Expression::Number(0)))
        };
        match self {
            Self::Wrap(wrapper) => {
                let has_results = !program.all_results().is_empty();
                program.visit(&mut |expression| {
                    let can_replace_result = has_results && never_has_value(expression);
                    if !can_replace_result {
                        *expression = Expression::Wrap(wrapper, take(expression));
                    }
                });
            }
            Self::Block => program.visit(&mut |expression| {
                *expression = Expression::Block(None, Vec::new(), take(expression));
            }),
            Self::Rename => program.visit(&mut |expression| {
                relabel(expression, |label| label.name ^= 1);
            }),
            Self::Unraw => program.visit(&mut |expression| {
                relabel(expression, |label| label.is_raw = false);
            }),
            Self::Reverse => program.is_reversed = !program.is_reversed,
            Self::Unroll => unroll(program),
            Self::Exchange => program.visit(&mut |expression| {
                if let Expression::If(then, otherwise) = expression {
                    std::mem::swap(then, otherwise);
                }
            }),
            Self::Disabled(condition) => {
                for function in &mut program.functions {
                    for (index, operation) in OPERATIONS.into_iter().enumerate() {
                        let operation = Expression::Operate(operation, Handling::Propagate);
                        let disabled = Expression::Conditional(condition, Box::new(operation));
                        function.insert(index.min(function.len()), disabled);
                    }
                }
            }
            Self::Split => {
                for contract in contracts {
                    contract.notation = Notation::Split;
                }
            }
            Self::Enclose => {
                for result in program.results.iter_mut().flatten() {
                    *result = Fallible::Block(Vec::new(), Box::new(result.clone()));
                }
            }
            Self::Rebuild => {
                for result in program.results.iter_mut().flatten() {
                    let arms = [true, false].map(|is_success| Arm {
                        condition: None,
                        pattern: Pattern::Variant(Spelled::Short, is_success, Part::Bound, false),
                        guard: None,
                        body: Fallible::Construct(
                            Spelled::Short,
                            is_success,
                            Box::new(Expression::Bound),
                        ),
                    });
                    *result = Fallible::Match(Box::new(result.clone()), arms.into());
                }
            }
            Self::Weaken => {
                let bounds =
                    contracts.iter_mut().rev().take(1).flat_map(|contract| {
                        contract.success.iter_mut().chain(&mut contract.failure)
                    });
                for bound in bounds {
                    let (least, greatest) = bound.range();
                    let least = least.saturating_sub(1);
                    *bound = match greatest.checked_add(1) {
                        Some(greatest) => Bound::Between(least, greatest),
                        None => Bound::AtLeast(least),
                    };
                }
            }
        }
        subject
    }
}

/// Whether the decision about the changed program is right.
fn is_preserved(changes: &[Change], before: &Decision, after: &Decision) -> bool {
    let is_accepted = *after == Decision::Accepted;
    let relies_on_names = changes.contains(&Change::Split);
    match (before, after) {
        (Decision::Accepted, Decision::Rejected(message) | Decision::Undecided(message))
            if relies_on_names && is_about_names(message) =>
        {
            return true;
        }
        (Decision::Accepted, _) => return is_accepted,
        _ => {}
    }
    let is_easier = |change: &_| {
        matches!(
            change,
            Change::Weaken | Change::Unroll | Change::Split | Change::Rebuild
        )
    };
    changes.iter().any(is_easier) || !is_accepted
}

/// Whether a program does the same if its loops are written out.
fn is_unrolled(program: &Program) -> bool {
    let mut other = program.clone();
    unroll(&mut other);
    let main = program.functions.len() - 1;
    explore(program, main).all == explore(&other, main).all
}

/// Generates a program and up to four changes.
///
/// Most contracts are as narrow as possible, but not too narrow. If the compiler rejected the program
/// anyway, a change could not make a difference.
fn draw(tc: &TestCase) -> (Subject, Vec<Change>) {
    let number =
        |greatest: usize| tc.draw_silent(gs::integers::<usize>().min_value(0).max_value(greatest));
    let mut subject = Subject::draw(tc, Dialect::Extended);
    if number(3) > 0 {
        let executions = explore(&subject.program, subject.program.functions.len() - 1);
        subject = Subject::new(subject.program, Contract::narrowest(&executions.all));
    }
    let length = 1 + number(3);
    let changes = (0..length).map(|_| CHANGES[number(CHANGES.len() - 1)]);
    (subject, changes.collect())
}

/// Like [`draw`], for contracts that depend on the outcome.
fn draw_outcomes(tc: &TestCase) -> (Subject, Vec<Change>) {
    let number =
        |greatest: usize| tc.draw_silent(gs::integers::<usize>().min_value(0).max_value(greatest));
    let mut subject = Subject::draw(tc, Dialect::Outcomes);
    if number(3) > 0 {
        let notations = [Notation::Split, Notation::Mixed, Notation::Flat];
        let notations = [(); 3].map(|()| notations[number(2)]);
        let executions = explore(&subject.program, subject.program.functions.len() - 1);
        let contract = match notations[0] {
            Notation::Flat => Contract::narrowest(&executions.all),
            notation => Contract::narrowest_by_outcome(&executions.all, notation),
        };
        subject = Subject::with_notation(subject.program, contract, |function| {
            notations[(function + 1) % 3]
        });
    }
    let length = 1 + number(3);
    let changes = (0..length).map(|_| OUTCOME_CHANGES[number(OUTCOME_CHANGES.len() - 1)]);
    (subject, changes.collect())
}

fn examine(compiler: &Compiler, cases: &[(Subject, Vec<Change>)]) -> Vec<Option<String>> {
    let changed = cases.iter().map(|(subject, changes)| {
        let subject = subject.clone();
        changes
            .iter()
            .fold(subject, |subject, change| change.apply(&subject))
    });
    let subjects = cases.iter().map(|(subject, _)| subject.clone());
    let subjects: Vec<_> = subjects.chain(changed).collect();
    let decisions = compiler.check(&subjects);
    let decisions = decisions.unwrap_or_else(|failure| panic!("{failure}"));
    let accepted = decisions
        .iter()
        .filter(|decision| **decision == Decision::Accepted);
    if cases.len() > 1 {
        println!(
            "{} pairs, {} accepted programs",
            cases.len(),
            accepted.count()
        );
    }
    let results = cases.iter().enumerate().map(|(index, (subject, changes))| {
        let other = index + cases.len();
        let (before, after) = (&decisions[index], &decisions[other]);
        let failure = || {
            let (source, changed) = (subject.source(), subjects[other].source());
            format!("{source}// {before:?}\n\n// {changes:?}\n{changed}// {after:?}")
        };
        let is_right = is_preserved(changes, before, after) && is_unrolled(&subject.program);
        (!is_right).then(failure)
    });
    results.collect()
}

#[test]
fn equivalent_programs_have_the_same_decision() {
    compare(draw);
}

#[test]
fn equivalent_results_have_the_same_decision() {
    compare(draw_outcomes);
}

fn compare(draw: fn(&TestCase) -> (Subject, Vec<Change>)) {
    let compiler = compiler(env!("CARGO_TARGET_TMPDIR"));
    let settings = || settings(600, 6_000, 60_000);
    let cases = search::collect(settings(), draw);
    let failures = examine(&compiler, &cases);
    let known: Vec<_> = cases.into_iter().zip(failures).collect();
    let examine = |case: &_| examine(&compiler, std::slice::from_ref(case)).remove(0);
    search::report(settings(), draw, &known, examine);
}
