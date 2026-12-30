//! Tries every small program of a certain form, and the programs that were once accepted by mistake.

use efekt_testing::Program;
use efekt_testing::compiler::{Decision, Subject};
use efekt_testing::contract::Bound;
use efekt_testing::interpreter::explore;
use efekt_testing::program::{
    Expression, Handling, Hidden, Label, OPERATORS, Operation, PAIRS, Target,
};
use efekt_testing::subject::{UNLIMITED, compiler};

const LABEL: Option<Label> = Some(Label {
    name: 0,
    is_raw: false,
});

const RAW: Option<Label> = Some(Label {
    name: 0,
    is_raw: true,
});

const READ: Expression = Expression::Operate(Operation::Read, Handling::Ignore);

fn number(number: u8) -> Expression {
    Expression::Number(number)
}

fn block(value: Expression) -> Expression {
    Expression::Block(LABEL, Vec::new(), Box::new(value))
}

/// Contracts for the number of reads, which are too narrow by one.
fn narrow_contracts(statements: Vec<Expression>) -> Vec<Subject> {
    let program = Program {
        functions: vec![statements],
        is_reversed: false,
    };
    let counts = explore(&program, 0).all;
    let greatest = counts.iter().map(|execution| execution.counts()[0]).max();
    let bounds = [
        greatest
            .and_then(|greatest| greatest.checked_sub(1))
            .map(Bound::AtMost),
        Some(Bound::AtLeast(1)),
        Some(Bound::Exactly(1)),
        Some(Bound::Exactly(2)),
    ];
    let subjects = bounds.into_iter().flatten().map(|bound| {
        let mut contract = UNLIMITED;
        contract.0[0] = bound;
        Subject::new(program.clone(), contract)
    });
    subjects
        .filter(|subject| subject.violation().is_some())
        .collect()
}

/// Checks that the compiler rejects each of the programs.
fn reject(subjects: &[Subject]) {
    let compiler = compiler(env!("CARGO_TARGET_TMPDIR"));
    let decisions = compiler
        .check(subjects)
        .unwrap_or_else(|failure| panic!("{failure}"));
    println!(
        "{} programs, {} compilations",
        subjects.len(),
        compiler.runs()
    );
    let results = subjects.iter().zip(decisions);
    let mistakes = results.filter(|(_, decision)| !matches!(decision, Decision::Rejected(_)));
    let mistakes = mistakes.map(|(subject, decision)| {
        let violation = subject.violation();
        format!(
            "{}// {decision:?}, violated by {violation:?}\n",
            subject.source()
        )
    });
    let mistakes: Vec<_> = mistakes.collect();
    assert!(
        mistakes.is_empty(),
        "{} mistakes\n{}",
        mistakes.len(),
        mistakes[0]
    );
}

/// Either operand can have an effect, or end the block, the function or everything.
///
/// None of the programs is a loop. The compiler does not count the iterations, so it would reject
/// every contract here, whether it knows the order or not.
#[test]
fn the_order_of_operands_matters_in_every_expression() {
    let operands = [
        READ,
        Expression::Operate(Operation::Read, Handling::Propagate),
        Expression::Break(LABEL, Some(Box::new(number(1)))),
        Expression::Return(true, Box::new(number(1))),
        Expression::Panic,
    ];
    let mut expressions = Vec::new();
    for left in &operands {
        for right in &operands {
            let left = || Box::new(left.clone());
            let right = || Box::new(right.clone());
            let one = || Box::new(number(1));
            let pairs = PAIRS
                .iter()
                .map(|pair| Expression::Pair(*pair, left(), right()));
            expressions.extend(pairs);
            for target in [Target::Primitive, Target::Indexed, Target::Overloaded] {
                let operators = 0..OPERATORS.len();
                let assignments = operators
                    .map(|operator| Expression::Compound(operator, target, left(), right()));
                expressions.extend(assignments);
            }
            expressions.extend([
                Expression::Assign(left(), right()),
                Expression::Lazy(true, left(), right()),
                Expression::Lazy(false, left(), right()),
                Expression::LetElse(left(), right()),
                Expression::LetChain(left(), right(), one()),
                Expression::LetChain(left(), one(), right()),
                Expression::If(left(), right()),
                Expression::Match(left(), one(), Box::new([*right(), *right(), *right()])),
                Expression::While(None, left(), vec![*right()]),
            ]);
        }
    }
    let subjects = expressions
        .into_iter()
        .flat_map(|expression| narrow_contracts(vec![block(expression)]));
    reject(&subjects.collect::<Vec<_>>());
}

/// The minimal programs that Hegel found in an earlier version, or that led to a rule of the checker.
#[test]
fn earlier_mistakes_do_not_return() {
    let disabled = |expression| Expression::Conditional(2, Box::new(expression));
    let programs = [
        // The label of a `break` as a raw identifier.
        vec![
            block(Expression::Break(RAW, Some(Box::new(number(0))))),
            READ,
        ],
        vec![block(Expression::Break(RAW, Some(Box::new(number(0)))))],
        // An attribute as a raw identifier.
        vec![disabled(Expression::Panic)],
        vec![disabled(Expression::Return(true, Box::new(number(0))))],
        vec![disabled(READ), Expression::Discard(Operation::Read)],
        // A jump that the definition of a macro contains.
        vec![Expression::Hidden(Hidden::Return), READ],
        vec![Expression::Hidden(Hidden::Propagate), READ],
        vec![Expression::Loop(
            None,
            vec![Expression::Hidden(Hidden::Break(true))],
        )],
        vec![Expression::Hidden(Hidden::Read)],
    ];
    let subjects: Vec<_> = programs.into_iter().flat_map(narrow_contracts).collect();
    reject(&subjects);
}
