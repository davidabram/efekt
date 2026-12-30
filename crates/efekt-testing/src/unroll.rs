//! Writes the iterations of loops one after the other, which must not change what a program does.

use crate::Program;
use crate::program::{Expression, Hidden, Label, Pair, Range, Spelling};

/// The labels of the blocks that replace a loop and one of its iterations. No generated program has
/// them.
#[derive(Clone, Copy)]
struct Labels {
    outer: Label,
    inner: Label,
}

impl Labels {
    fn new(depth: u8) -> Self {
        let label = |name| Label {
            name,
            is_raw: false,
        };
        Self {
            outer: label(2 * depth + 2),
            inner: label(2 * depth + 3),
        }
    }
}

/// What the names in the body of a loop refer to.
#[derive(Clone, Copy)]
struct Scope {
    /// The label of the loop, unless something in its body has the same one.
    name: Option<u8>,
    /// Whether there is no other loop in between.
    is_innermost: bool,
    /// Whether the variable is still that of the loop.
    is_visible: bool,
}

/// Replaces every `for` whose iterations are known by its iterations.
///
/// They become the operands of a sum, because a statement would change what the function returns. A
/// `break` leaves a block around all of them, and a `continue` a block around one of them. A loop
/// stays if a macro in its body hides a `break`, or if a negative number would have to be written.
pub fn unroll(program: &mut Program) {
    for statement in program.functions.iter_mut().flatten() {
        replace(statement, 0);
    }
}

fn replace(expression: &mut Expression, depth: u8) {
    let written_out = write_out(expression, Labels::new(depth));
    let depth = depth + u8::from(written_out.is_some());
    if let Some(blocks) = written_out {
        *expression = blocks;
    }
    for part in expression.parts() {
        replace(part, depth);
    }
}

fn write_out(expression: &Expression, labels: Labels) -> Option<Expression> {
    let (label, values, statements, is_visible) = match expression {
        Expression::For(label, count, statements) => {
            let values = 0..i8::try_from(*count).ok()?;
            (label, values.collect(), statements, false)
        }
        Expression::Range(label, range, statements) => (label, values(*range)?, statements, true),
        _ => return None,
    };
    let scope = Scope {
        name: label.map(|label| label.name),
        is_innermost: true,
        is_visible,
    };
    let iterations = values.into_iter().map(|value| {
        let mut statements = statements.clone();
        let is_replaced = statements
            .iter_mut()
            .all(|statement| substitute(statement, value, labels, scope));
        is_replaced.then(|| block(labels.inner, statements))
    });
    let iterations = iterations.collect::<Option<Vec<_>>>()?.into_iter().rev();
    let sequence = iterations.reduce(|following, iteration| {
        Expression::Pair(Pair::Binary, Box::new(iteration), Box::new(following))
    });
    let sequence = sequence.unwrap_or(Expression::Number(0));
    Some(Expression::Block(
        Some(labels.outer),
        Vec::new(),
        Box::new(sequence),
    ))
}

fn block(label: Label, statements: Vec<Expression>) -> Expression {
    Expression::Block(Some(label), statements, Box::new(Expression::Number(0)))
}

fn values(range: Range) -> Option<Vec<i8>> {
    let values = range.start..range.end + i8::from(range.is_inclusive);
    match range.spelling {
        Spelling::Dependent => None,
        Spelling::Reversed => Some(values.rev().collect()),
        _ => Some(values.collect()),
    }
}

/// Replaces the variable of a loop and the jumps that refer to it. Returns whether that is possible.
fn substitute(expression: &mut Expression, value: i8, labels: Labels, mut scope: Scope) -> bool {
    let refers = |label: Option<Label>| match label {
        Some(label) => scope.name == Some(label.name),
        None => scope.is_innermost,
    };
    let leave = |label| Expression::Break(Some(label), Some(Box::new(Expression::Number(0))));
    match expression {
        Expression::Break(label, _) if refers(*label) => *expression = leave(labels.outer),
        Expression::Continue(label) if refers(*label) => *expression = leave(labels.inner),
        Expression::Hidden(Hidden::Break(_)) if scope.is_innermost => return false,
        Expression::Variable if scope.is_visible => match u8::try_from(value) {
            Ok(value) => *expression = Expression::Number(value),
            Err(_) => return false,
        },
        Expression::Range(_, range, _) if scope.is_visible => {
            if range.spelling == Spelling::Dependent {
                range.end = value;
                range.spelling = Spelling::Literal;
            }
            scope.is_visible = false;
        }
        _ => {}
    }
    let label = match expression {
        Expression::Block(label, ..) => *label,
        Expression::Loop(label, _)
        | Expression::While(label, ..)
        | Expression::For(label, ..)
        | Expression::Range(label, ..)
        | Expression::Repeat(label, ..)
        | Expression::Until(label, ..) => {
            scope.is_innermost = false;
            *label
        }
        _ => None,
    };
    scope.name = scope
        .name
        .filter(|name| label.is_none_or(|label| label.name != *name));
    let mut parts = expression.parts().into_iter();
    parts.all(|part| substitute(part, value, labels, scope))
}
