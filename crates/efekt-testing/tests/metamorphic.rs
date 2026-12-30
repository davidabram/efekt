//! Changes programs in ways that must not change the decision of the compiler.

use efekt_testing::compiler::{Compiler, Decision, Subject};
use efekt_testing::contract::Bound;
use efekt_testing::profile::settings;
use efekt_testing::program::{Expression, Handling, Label, OPERATIONS, Wrapper};
use efekt_testing::search;
use efekt_testing::subject::compiler;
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
    /// Writes every label the other way, as a raw identifier or not.
    Raw,
    /// Lists services and effects in the other order.
    Reverse,
    /// Exchanges the branches of every `if`.
    Exchange,
    /// Adds statements that do not exist in the compiled program.
    Disabled(usize),
    /// Allows one more and one less.
    Weaken,
}

const CHANGES: [Change; 16] = [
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
    Change::Raw,
    Change::Reverse,
    Change::Exchange,
    Change::Disabled(1),
    Change::Disabled(3),
    Change::Weaken,
];

fn relabel(expression: &mut Expression, change: impl Fn(&mut Label)) {
    match expression {
        Expression::Block(Some(label), ..)
        | Expression::Loop(Some(label), _)
        | Expression::While(Some(label), ..)
        | Expression::For(Some(label), ..)
        | Expression::Break(Some(label), _)
        | Expression::Continue(Some(label)) => change(label),
        _ => {}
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
            Self::Wrap(wrapper) => program.visit(&mut |expression| {
                *expression = Expression::Wrap(wrapper, take(expression));
            }),
            Self::Block => program.visit(&mut |expression| {
                *expression = Expression::Block(None, Vec::new(), take(expression));
            }),
            Self::Rename => program.visit(&mut |expression| {
                relabel(expression, |label| label.name = 1 - label.name);
            }),
            Self::Raw => program.visit(&mut |expression| {
                relabel(expression, |label| label.is_raw = !label.is_raw);
            }),
            Self::Reverse => program.is_reversed = !program.is_reversed,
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
            Self::Weaken => {
                for bound in contracts.iter_mut().flat_map(|contract| &mut contract.0) {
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

    /// Whether the decision about the changed program is right.
    fn preserves(self, before: &Decision, after: &Decision) -> bool {
        let is_accepted = *after == Decision::Accepted;
        match before {
            Decision::Accepted => is_accepted,
            _ => self == Self::Weaken || !is_accepted,
        }
    }
}

fn examine(compiler: &Compiler, cases: &[(Subject, Change)]) -> Vec<Option<String>> {
    let changed = cases.iter().map(|(subject, change)| change.apply(subject));
    let subjects = cases.iter().map(|(subject, _)| subject.clone());
    let subjects: Vec<_> = subjects.chain(changed).collect();
    let decisions = compiler.check(&subjects);
    let decisions = decisions.unwrap_or_else(|failure| panic!("{failure}"));
    let results = cases.iter().enumerate().map(|(index, (subject, change))| {
        let other = index + cases.len();
        let (before, after) = (&decisions[index], &decisions[other]);
        let failure = || {
            let (source, changed) = (subject.source(), subjects[other].source());
            format!("{source}// {before:?}\n\n// {change:?}\n{changed}// {after:?}")
        };
        (!change.preserves(before, after)).then(failure)
    });
    results.collect()
}

#[test]
fn equivalent_programs_have_the_same_decision() {
    let compiler = compiler(env!("CARGO_TARGET_TMPDIR"));
    let settings = || settings(600, 6_000, 60_000);
    let draw = |tc: &TestCase| {
        let change = gs::integers::<usize>()
            .min_value(0)
            .max_value(CHANGES.len() - 1);
        (Subject::draw(tc), CHANGES[tc.draw_silent(change)])
    };
    let cases = search::collect(settings(), draw);
    let failures = examine(&compiler, &cases);
    println!("{} pairs, {} compilations", cases.len(), compiler.runs());
    let known: Vec<_> = cases.into_iter().zip(failures).collect();
    let examine = |case: &_| examine(&compiler, std::slice::from_ref(case)).remove(0);
    search::report(settings(), draw, &known, examine);
}
