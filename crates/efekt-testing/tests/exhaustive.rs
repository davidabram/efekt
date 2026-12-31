//! Tries every small program of a certain form, and the programs that were once accepted by mistake.

use efekt_testing::Program;
use efekt_testing::compiler::{Decision, Subject};
use efekt_testing::contract::{Bound, Contract};
use efekt_testing::interpreter::explore;
use efekt_testing::program::{
    COMBINATIONS, CONDITIONS, Condition, Expression, Handling, Hidden, Label, OPERATORS, Operation,
    PAIRS, Range, SPELLINGS, Spelling, Target, WRAPPERS,
};
use efekt_testing::subject::{UNLIMITED, compiler};
use efekt_testing::unroll::unroll;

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
        results: Vec::new(),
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
        contract.success[0] = bound;
        contract.failure[0] = bound;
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

/// Every expression that has two operands. They do nothing, read, or leave the block or the function.
///
/// None of them is a loop with an unknown number of iterations. The compiler would reject every contract
/// of such a loop, whatever it knows about the operands.
fn expressions_with_two_operands() -> Vec<Expression> {
    let operands = [
        number(1),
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
            let conditions = [
                Condition::Positive(*left()),
                Condition::Let(*left()),
                Condition::Not(Box::new(Condition::Positive(*left()))),
            ];
            expressions.extend(conditions.into_iter().flat_map(|condition| {
                let condition = || Box::new(condition.clone());
                [
                    Expression::Branch(condition(), right(), one()),
                    Expression::Branch(condition(), one(), right()),
                ]
            }));
        }
    }
    expressions
}

/// Either operand can have an effect, or end the block, the function or everything.
#[test]
fn the_order_of_operands_matters_in_every_expression() {
    let programs = expressions_with_two_operands().into_iter();
    let subjects = programs.flat_map(|expression| narrow_contracts(vec![block(expression)]));
    reject(&subjects.collect::<Vec<_>>());
}

/// Neither an effect nor a jump in it counts if the compiler removes the statement.
#[test]
fn an_expression_matters_only_if_it_is_not_removed() {
    let [kept, removed] = [0, 1];
    let programs = expressions_with_two_operands().into_iter();
    let programs = programs.flat_map(|expression| {
        let in_statement = |condition, expression: &Expression| {
            block(Expression::Conditional(
                condition,
                Box::new(expression.clone()),
            ))
        };
        let repeat = |expression| Expression::For(None, 2, vec![expression]);
        let in_loops = repeat(in_statement(removed, &repeat(expression.clone())));
        [
            vec![in_statement(kept, &expression), READ],
            vec![in_statement(removed, &expression), READ],
            vec![in_loops, READ],
        ]
    });
    reject(&programs.flat_map(narrow_contracts).collect::<Vec<_>>());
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
    let programs = expressions.into_iter().map(block).flat_map(|expression| {
        let is_last = vec![expression.clone()];
        [is_last, vec![expression, READ]]
    });
    reject(&programs.flat_map(narrow_contracts).collect::<Vec<_>>());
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

fn leave_if_decided(jump: Expression) -> Expression {
    Expression::If(Box::new(jump), Box::new(number(0)))
}

/// Checks that the narrowest contract of every program is accepted and that narrower ones are not,
/// whether the loops are written out or not.
///
/// The contracts declare every effect that a program mentions. The compiler requires that for a loop
/// in the unreachable part of another one, although it does not require it for other unreachable code.
fn count_exactly(programs: impl IntoIterator<Item = Vec<Expression>>) {
    let mut subjects = Vec::new();
    for statements in programs {
        let narrow = narrow_contracts(statements.clone());
        let program = Program {
            functions: vec![statements],
            results: Vec::new(),
            parameters: Vec::new(),
            is_reversed: false,
        };
        let executions = explore(&program, 0);
        assert!(executions.is_exhaustive);
        let mut contract = UNLIMITED;
        let bound = match Contract::narrowest(&executions.all).success[0] {
            Bound::Undeclared => Bound::AtMost(0),
            bound => bound,
        };
        contract.success[0] = bound;
        contract.failure[0] = bound;
        subjects.push((true, Subject::new(program, contract)));
        subjects.extend(narrow.into_iter().map(|subject| (false, subject)));
    }
    let written_out = subjects.iter().map(|(is_valid, subject)| {
        let mut subject = subject.clone();
        unroll(&mut subject.program);
        (*is_valid, subject)
    });
    let subjects: Vec<_> = written_out.chain(subjects.iter().cloned()).collect();
    let (is_valid, subjects): (Vec<_>, Vec<_>) = subjects.into_iter().unzip();
    let decisions = compiler(env!("CARGO_TARGET_TMPDIR")).check(&subjects);
    let decisions = decisions.unwrap_or_else(|failure| panic!("{failure}"));
    println!("{} programs", subjects.len());
    let results = is_valid.iter().zip(subjects.iter().zip(&decisions));
    let mistakes = results.filter(|(is_valid, (_, decision))| match decision {
        Decision::Accepted => !**is_valid,
        Decision::Rejected(_) => **is_valid,
        Decision::Undecided(_) | Decision::Invalid(_) => true,
    });
    let mistakes: Vec<_> = mistakes
        .map(|(_, (subject, decision))| format!("{}// {decision:?}\n", subject.source()))
        .collect();
    assert!(
        mistakes.is_empty(),
        "{} mistakes\n{}",
        mistakes.len(),
        mistakes[0]
    );
}

/// The iterations of a loop count exactly, however each of them can end.
#[test]
fn every_way_to_end_an_iteration_is_counted_exactly() {
    let value = || Box::new(number(1));
    let jumps = [
        Expression::Break(None, None),
        Expression::Continue(None),
        Expression::Return(true, value()),
        Expression::Return(false, value()),
        Expression::Panic,
    ];
    let statements = [
        READ,
        Expression::Operate(Operation::Read, Handling::Propagate),
    ];
    let statements = statements.into_iter().chain(jumps.clone());
    let statements = statements.chain(jumps.map(leave_if_decided));
    let statements: Vec<_> = statements.collect();
    let pairs = statements.iter().flat_map(|first| {
        let second = statements.iter();
        second.map(|second| vec![first.clone(), second.clone()])
    });
    let single = statements.iter().map(|statement| vec![statement.clone()]);
    let bodies: Vec<_> = single.chain(pairs).collect();
    count_exactly([0, 1, 3].into_iter().flat_map(|count| {
        let bodies = bodies.iter().cloned();
        bodies.map(move |body| vec![Expression::For(None, count, body), READ])
    }));
}

/// A loop without a known number of iterations has a limit if nothing begins a second one.
#[test]
fn loops_that_never_repeat_are_counted_exactly() {
    let value = || Box::new(number(1));
    let statements = |jump: Expression| {
        let jumps = [
            jump,
            Expression::Return(true, value()),
            Expression::Return(false, value()),
        ];
        let statements = [
            READ,
            Expression::Operate(Operation::Read, Handling::Propagate),
        ];
        let statements = statements.into_iter().chain(jumps.clone());
        statements
            .chain(jumps.map(leave_if_decided))
            .collect::<Vec<_>>()
    };
    let end_of_loop = || Expression::Break(None, Some(value()));
    let end = || Expression::Break(None, None);
    let mut programs = Vec::new();
    for first in statements(end_of_loop()) {
        for second in statements(end_of_loop()) {
            let body = vec![first.clone(), second];
            let iteration = Expression::Until(None, false, body, value());
            programs.push(vec![iteration, READ]);
        }
    }
    for condition in [number(1), READ] {
        for first in statements(end()) {
            for second in statements(end()) {
                let body = vec![first.clone(), second, end()];
                let condition = Box::new(condition.clone());
                programs.push(vec![Expression::While(None, condition, body), READ]);
            }
        }
    }
    count_exactly(programs);
}

/// A jump can also end an iteration of the loop around the innermost one.
#[test]
fn nested_loops_are_counted_exactly() {
    let jumps = [
        Expression::Break(None, None),
        Expression::Continue(None),
        Expression::Break(LABEL, None),
        Expression::Continue(LABEL),
        Expression::Return(true, Box::new(number(1))),
    ];
    let jumps = jumps.clone().into_iter().chain(jumps.map(leave_if_decided));
    let mut programs = Vec::new();
    for jump in jumps {
        for position in 0..5 {
            for (outer, inner) in [(1, 2), (2, 1), (2, 2)] {
                let is_small = outer * inner < 4;
                let mut body = vec![READ];
                let mut statements = vec![READ; usize::from(is_small)];
                match position {
                    0 => body.insert(0, jump.clone()),
                    1 => body.push(jump.clone()),
                    _ => {}
                }
                let index = statements.len().min(usize::from(position % 2 == 0));
                statements.insert(index, Expression::For(None, inner, body));
                match position {
                    2 => statements.insert(0, jump.clone()),
                    3 => statements.insert(1, jump.clone()),
                    4 => statements.push(jump.clone()),
                    _ => {}
                }
                let mut program = vec![Expression::For(LABEL, outer, statements)];
                if is_small {
                    program.push(READ);
                }
                programs.push(program);
            }
        }
    }
    count_exactly(programs);
}

/// Every way to write a range that the compiler can count. An array without elements is written as
/// `[0; 0]`, which the macro does not count.
#[test]
fn every_range_is_counted_exactly() {
    let countable = SPELLINGS.into_iter().filter(|spelling| {
        !matches!(
            spelling,
            Spelling::Reversed | Spelling::Variable | Spelling::Dependent
        )
    });
    let mut programs = Vec::new();
    for spelling in countable {
        for start in -2..3 {
            for end in -2..5 {
                for is_inclusive in [false, true] {
                    let range = Range {
                        start,
                        end,
                        is_inclusive,
                        spelling,
                    };
                    let is_empty = start >= end + i8::from(is_inclusive);
                    if spelling != Spelling::Array || !is_empty {
                        programs.push(vec![Expression::Range(None, range, vec![READ])]);
                    }
                }
            }
        }
    }
    count_exactly(programs);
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
