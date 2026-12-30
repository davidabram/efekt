//! Tries every small program of a certain form, and the programs that were once accepted by mistake.

use efekt_testing::Program;
use efekt_testing::compiler::{Decision, Subject};
use efekt_testing::contract::Bound;
use efekt_testing::interpreter::explore;
use efekt_testing::program::{
    COMBINATIONS, CONDITIONS, Expression, Handling, Hidden, Label, OPERATORS, Operation, PAIRS,
    Target, WRAPPERS,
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
    narrow_contracts_of_last(vec![statements])
}

fn narrow_contracts_of_last(functions: Vec<Vec<Expression>>) -> Vec<Subject> {
    let program = Program {
        functions,
        parameters: Vec::new(),
        is_reversed: false,
    };
    let counts = explore(&program, program.functions.len() - 1).all;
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

/// Puts two operands at different positions, in every way. The other positions keep their value.
fn place<const N: usize>(values: [u8; N], operands: &[Expression]) -> Vec<[Expression; N]> {
    let positions = (0..N).flat_map(|last| (0..last).map(move |first| (first, last)));
    let parts = positions.flat_map(|(first, last)| {
        operands.iter().flat_map(move |left| {
            operands.iter().map(move |right| {
                let mut parts = values.map(number);
                parts[first] = left.clone();
                parts[last] = right.clone();
                parts
            })
        })
    });
    parts.collect()
}

/// Every branch counts, wherever the effects and jumps are.
#[test]
fn every_branch_matters() {
    let operands = [
        READ,
        Expression::Break(LABEL, Some(Box::new(number(1)))),
        Expression::Return(false, Box::new(number(1))),
        number(1),
    ];
    let mut expressions = Vec::new();
    for value in 0..3 {
        for [value, guard, first, second, third] in place([value, 1, 0, 0, 0], &operands) {
            let arms = Box::new([first, second, third]);
            expressions.push(Expression::Match(Box::new(value), Box::new(guard), arms));
        }
    }
    for parts in place([1, 1, 1], &operands) {
        let [first, second, third] = parts.map(Box::new);
        expressions.push(Expression::LetChain(first, second, third));
    }
    for parts in place([1, 1], &operands) {
        let [first, second] = parts.map(Box::new);
        expressions.extend([
            Expression::If(first.clone(), second.clone()),
            Expression::Lazy(true, first.clone(), second.clone()),
            Expression::Lazy(false, first.clone(), second.clone()),
            Expression::LetElse(first.clone(), second.clone()),
            Expression::Block(None, vec![*first], second),
        ]);
    }
    let subjects = expressions.into_iter();
    let subjects = subjects.flat_map(|expression| narrow_contracts(vec![block(expression)]));
    reject(&subjects.collect::<Vec<_>>());
}

/// What follows an expression counts, unless the expression never completes.
#[test]
fn an_effect_after_every_expression_matters() {
    let operands = [number(1), READ, Expression::Discard(Operation::Read)];
    let mut expressions = Vec::new();
    for operand in operands {
        let operand = || Box::new(operand.clone());
        expressions.extend(WRAPPERS.map(|wrapper| Expression::Wrap(wrapper, operand())));
        let conditions = 0..CONDITIONS.len();
        let conditions = conditions.map(|condition| Expression::Conditional(condition, operand()));
        expressions.extend(conditions);
        expressions.extend([
            *operand(),
            Expression::Block(LABEL, Vec::new(), operand()),
            Expression::Block(None, Vec::new(), operand()),
            Expression::Loop(None, vec![*operand()]),
            Expression::Loop(None, vec![Expression::Break(None, Some(operand()))]),
            Expression::For(None, 1, vec![*operand()]),
            Expression::For(None, 1, vec![Expression::Break(None, None)]),
            Expression::For(None, 1, vec![Expression::Continue(None)]),
            Expression::While(None, operand(), vec![Expression::Break(None, None)]),
        ]);
    }
    let subjects = expressions.into_iter();
    let subjects = subjects.flat_map(|expression| narrow_contracts(vec![expression, READ]));
    reject(&subjects.collect::<Vec<_>>());
}

/// The second effect of a combinator runs only if the first one ends as the combinator requires.
#[test]
fn both_parts_of_every_combinator_matter() {
    let fail = || Expression::Return(false, Box::new(number(1)));
    let bodies = [
        Vec::new(),
        vec![READ],
        vec![fail()],
        vec![READ, fail()],
        vec![Expression::Operate(Operation::Read, Handling::Propagate)],
    ];
    let mut subjects = Vec::new();
    for combination in COMBINATIONS {
        for first in &bodies {
            for second in &bodies {
                let last = Expression::Combine(combination, 0, 1, Handling::Ignore);
                let functions = vec![first.clone(), second.clone(), vec![last]];
                subjects.extend(narrow_contracts_of_last(functions));
            }
        }
    }
    reject(&subjects);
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
