//! Effectful programs, and how to generate them.
//!
//! The generator builds only programs that the compiler accepts without a contract, so nothing has to
//! be filtered. Its first choice is always the simplest one, which is what Hegel shrinks towards.

use hegel::{TestCase, generators as gs};

/// The number of labels.
pub const LABELS: usize = 4;

/// The names of the labels.
pub const LABEL_NAMES: [&str; LABELS] = ["Read", "Write", "Network", "Email"];

/// A call of a service method.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operation {
    /// Reads once, and can fail.
    Read,
    /// Writes once, and can fail.
    Write,
    /// Uses the network once, and can fail.
    Fetch,
    /// Sends one email.
    Send,
    /// Reads twice and writes once, and can fail.
    Synchronize,
    /// Reads once or not at all.
    Cached,
    /// Has no effects.
    Flush,
}

/// Every operation, the simplest one first.
pub const OPERATIONS: [Operation; 7] = [
    Operation::Read,
    Operation::Write,
    Operation::Fetch,
    Operation::Send,
    Operation::Synchronize,
    Operation::Cached,
    Operation::Flush,
];

/// What happens with an error.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handling {
    /// `?`
    Propagate,
    /// `.unwrap_or(0)`
    Ignore,
}

/// How an effect that is awaited is built from others.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Combination {
    /// `first.map(..)`
    Map,
    /// `first.map_err(..)`
    MapErr,
    /// `first.and_then(second)`
    AndThen,
    /// `first.or_else(second)`
    OrElse,
    /// `first.zip(second)`
    Zip,
}

/// An expression that evaluates two operands from left to right.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[expect(missing_docs, reason = "the names say it")]
pub enum Pair {
    Binary,
    Function,
    Method,
    Tuple,
    Array,
    Struct,
    Range,
    Index,
    Comparison,
}

/// What a compound assignment changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    /// An element of an array, by a primitive operator.
    Primitive,
    /// An element of a type that implements `IndexMut`, by a primitive operator.
    Indexed,
    /// An element of an array, by an operator that a type implements.
    Overloaded,
}

/// An expression that evaluates one operand, which is also its value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[expect(missing_docs, reason = "the names say it")]
pub enum Wrapper {
    Parentheses,
    Negation,
    Cast,
    Reference,
    Field,
    Element,
    Repetition,
    Propagation,
    Condition,
    Binding,
    MacroArgument,
}

/// Every wrapper, the simplest one first.
pub const WRAPPERS: [Wrapper; 11] = [
    Wrapper::Parentheses,
    Wrapper::Negation,
    Wrapper::Cast,
    Wrapper::Reference,
    Wrapper::Field,
    Wrapper::Element,
    Wrapper::Repetition,
    Wrapper::Propagation,
    Wrapper::Condition,
    Wrapper::Binding,
    Wrapper::MacroArgument,
];

/// Attributes that decide whether a statement exists, and whether it does.
pub const CONDITIONS: [(&str, bool); 4] = [
    ("cfg(all())", true),
    ("cfg(any())", false),
    ("r#cfg(any())", false),
    ("cfg_attr(all(), cfg(any()))", false),
];

/// What a macro does whose call does not show it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hidden {
    /// Returns 7.
    Return,
    /// Returns the error 7 with `?`.
    Propagate,
    /// Ends the innermost loop. The flag tells whether the loop has a value.
    Break(bool),
    /// Reads, and ignores an error.
    Read,
}

/// The compound assignment operators, without the `=`.
pub const OPERATORS: [&str; 10] = ["+", "-", "*", "/", "%", "^", "&", "|", "<<", ">>"];

/// The name of a label. Two scopes can have the same one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Label {
    /// Which name it is.
    pub name: u8,
    /// Whether it is written as a raw identifier.
    pub is_raw: bool,
}

/// An expression whose value is a number.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Expression {
    /// A literal.
    Number(u8),
    /// A decision of the environment.
    Decide,
    /// Awaits an operation.
    Operate(Operation, Handling),
    /// Creates an operation and drops it.
    Discard(Operation),
    /// Awaits an earlier function.
    Call(usize, Handling),
    /// Awaits a combination of two earlier functions.
    Combine(Combination, usize, usize, Handling),
    /// `if`, with a decision of the environment as the condition.
    If(Box<Self>, Box<Self>),
    /// `&&` if the flag is set, and `||` otherwise.
    Lazy(bool, Box<Self>, Box<Self>),
    /// `if let Some(..) = .. && ..`
    LetChain(Box<Self>, Box<Self>, Box<Self>),
    /// `match` with three arms and the guard of the second one.
    Match(Box<Self>, Box<Self>, Box<[Self; 3]>),
    /// `let Some(..) = .. else { return .. }`
    LetElse(Box<Self>, Box<Self>),
    /// Statements and a value.
    Block(Option<Label>, Vec<Self>, Box<Self>),
    /// `loop`, which ends if the environment decides so.
    Loop(Option<Label>, Vec<Self>),
    /// `while`, with a decision of the environment and an expression as the condition.
    While(Option<Label>, Box<Self>, Vec<Self>),
    /// `for`, with a constant number of iterations.
    For(Option<Label>, u8, Vec<Self>),
    /// `break`, from the innermost loop if there is no label.
    Break(Option<Label>, Option<Box<Self>>),
    /// `continue`, in the innermost loop if there is no label.
    Continue(Option<Label>),
    /// `return Ok(..)` if the flag is set, and `return Err(..)` otherwise.
    Return(bool, Box<Self>),
    /// `panic!()`
    Panic,
    /// A call of a macro.
    Hidden(Hidden),
    /// One operand.
    Wrap(Wrapper, Box<Self>),
    /// An expression in a statement with an attribute from [`CONDITIONS`].
    Conditional(usize, Box<Self>),
    /// Two operands.
    Pair(Pair, Box<Self>, Box<Self>),
    /// `a[..] = ..`
    Assign(Box<Self>, Box<Self>),
    /// `a[..] += ..`, with an index into [`OPERATORS`].
    Compound(usize, Target, Box<Self>, Box<Self>),
}

/// A list of functions, each of which can call those before it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Program {
    /// The bodies of the functions. The last one is where the program starts.
    pub functions: Vec<Vec<Expression>>,
}

/// A scope that a `break` can leave.
#[derive(Clone, Copy)]
struct Scope {
    label: Option<Label>,
    kind: Kind,
    /// Whether a `break` needs a label. This applies to blocks and to the condition of a `while`.
    needs_label: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Block,
    Loop,
    /// A loop that has no value.
    Iteration,
}

/// Where an expression appears.
#[derive(Clone)]
struct Context {
    /// The number of functions that can be called.
    functions: usize,
    scopes: Vec<Scope>,
    /// How deeply expressions can still nest.
    depth: u8,
}

impl Context {
    fn within(&self, label: Option<Label>, kind: Kind) -> Self {
        let mut inner = self.clone();
        inner.scopes.push(Scope {
            label,
            kind,
            needs_label: kind == Kind::Block,
        });
        inner
    }

    /// The condition of a `while`, in which its label is already visible.
    fn condition(&self, label: Option<Label>) -> Self {
        let mut inner = self.clone();
        inner.scopes.push(Scope {
            label,
            kind: Kind::Iteration,
            needs_label: true,
        });
        inner
    }

    /// Every way to refer to a scope in this position, with the kind of the scope.
    fn targets(&self) -> Vec<(Option<Label>, Kind)> {
        let mut targets = Vec::new();
        for (index, scope) in self.scopes.iter().enumerate().rev() {
            let is_innermost = index + 1 == self.scopes.len();
            if is_innermost && !scope.needs_label {
                targets.push((None, scope.kind));
            }
            let Some(label) = scope.label else { continue };
            let is_hidden = self.scopes[index + 1..]
                .iter()
                .any(|inner| inner.label.is_some_and(|inner| inner.name == label.name));
            if !is_hidden {
                for is_raw in [false, true] {
                    let name = label.name;
                    targets.push((Some(Label { name, is_raw }), scope.kind));
                }
            }
        }
        targets
    }
}

/// Generates a program.
#[must_use]
pub fn draw(tc: &TestCase, largest: usize, depth: u8) -> Program {
    let helpers = number(tc, 2);
    let functions = (0..=helpers).map(|functions| {
        let context = Context {
            functions,
            scopes: Vec::new(),
            depth,
        };
        body(tc, &context, largest)
    });
    Program {
        functions: functions.collect(),
    }
}

fn number(tc: &TestCase, greatest: usize) -> usize {
    tc.draw_silent(gs::integers::<usize>().min_value(0).max_value(greatest))
}

fn choose<T: Copy>(tc: &TestCase, values: &[T]) -> T {
    values[number(tc, values.len() - 1)]
}

fn flag(tc: &TestCase) -> bool {
    number(tc, 1) == 1
}

fn body(tc: &TestCase, context: &Context, largest: usize) -> Vec<Expression> {
    let length = number(tc, largest);
    (0..length).map(|_| expression(tc, context)).collect()
}

fn label(tc: &TestCase) -> Option<Label> {
    match number(tc, 4) {
        0 => None,
        name => Some(Label {
            name: u8::from(name > 2),
            is_raw: name % 2 == 0,
        }),
    }
}

fn handling(tc: &TestCase) -> Handling {
    choose(tc, &[Handling::Ignore, Handling::Propagate])
}

/// Generates an expression as a unit, so that Hegel can replace it by one of its parts.
fn expression(tc: &TestCase, context: &Context) -> Expression {
    let context = context.clone();
    tc.draw_silent(hegel::compose!(|tc| { alternative(tc, &context) }))
}

fn alternative(tc: &TestCase, context: &Context) -> Expression {
    let targets = context.targets();
    let loops: Vec<_> = targets
        .iter()
        .filter(|(_, kind)| *kind != Kind::Block)
        .collect();
    let has_functions = context.functions > 0;
    let greatest = if context.depth == 0 { 19 } else { 39 };
    match number(tc, greatest) {
        0 | 1 => return Expression::Number(u8::try_from(number(tc, 3)).unwrap_or_default()),
        2 => return Expression::Discard(choose(tc, &OPERATIONS)),
        3 => {
            return if flag(tc) {
                Expression::Panic
            } else {
                hidden(tc, &targets)
            };
        }
        15 => return Expression::Decide,
        4 | 5 => return Expression::Return(!flag(tc), Box::new(operand(tc, context))),
        6..=8 if !targets.is_empty() => {
            let (label, kind) = choose(tc, &targets);
            let value = (kind != Kind::Iteration).then(|| Box::new(operand(tc, context)));
            return Expression::Break(label, value);
        }
        9 | 10 if !loops.is_empty() => return Expression::Continue(choose(tc, &loops).0),
        11 if has_functions => return combination(tc, context),
        12 | 13 if has_functions => {
            return Expression::Call(number(tc, context.functions - 1), handling(tc));
        }
        6..=19 => return Expression::Operate(choose(tc, &OPERATIONS), handling(tc)),
        _ => {}
    }
    let part = || Box::new(operand(tc, context));
    match number(tc, 19) {
        0 => Expression::If(part(), part()),
        1 => Expression::Lazy(flag(tc), part(), part()),
        2 => Expression::LetChain(part(), part(), part()),
        3 => Expression::Match(part(), part(), Box::new([*part(), *part(), *part()])),
        4 => Expression::LetElse(part(), part()),
        5 | 6 => {
            let label = label(tc);
            let inner = match label {
                Some(_) => context.within(label, Kind::Block),
                None => context.clone(),
            };
            let statements = nested(tc, &inner);
            Expression::Block(label, statements, Box::new(operand(tc, &inner)))
        }
        7 => {
            let label = label(tc);
            Expression::Loop(label, nested(tc, &context.within(label, Kind::Loop)))
        }
        8 => {
            let label = label(tc);
            let condition = Box::new(operand(tc, &context.condition(label)));
            let inner = context.within(label, Kind::Iteration);
            Expression::While(label, condition, nested(tc, &inner))
        }
        9 => {
            let label = label(tc);
            let count = u8::try_from(number(tc, 2)).unwrap_or_default();
            let inner = context.within(label, Kind::Iteration);
            Expression::For(label, count, nested(tc, &inner))
        }
        10 | 11 => {
            let pairs = [
                Pair::Binary,
                Pair::Function,
                Pair::Method,
                Pair::Tuple,
                Pair::Array,
                Pair::Struct,
                Pair::Range,
                Pair::Index,
                Pair::Comparison,
            ];
            Expression::Pair(choose(tc, &pairs), part(), part())
        }
        12 => Expression::Assign(part(), part()),
        13 | 14 => Expression::Wrap(choose(tc, &WRAPPERS), part()),
        15 => Expression::Conditional(number(tc, CONDITIONS.len() - 1), part()),
        _ => {
            let targets = [Target::Primitive, Target::Indexed, Target::Overloaded];
            let operator = number(tc, OPERATORS.len() - 1);
            Expression::Compound(operator, choose(tc, &targets), part(), part())
        }
    }
}

/// A macro hides what it does, so the compiler rejects most of these programs.
fn hidden(tc: &TestCase, targets: &[(Option<Label>, Kind)]) -> Expression {
    let innermost = targets.iter().find(|(label, _)| label.is_none());
    Expression::Hidden(match (number(tc, 3), innermost) {
        (0, _) => Hidden::Return,
        (1, _) => Hidden::Propagate,
        (2, Some((_, kind))) => Hidden::Break(*kind == Kind::Loop),
        _ => Hidden::Read,
    })
}

fn combination(tc: &TestCase, context: &Context) -> Expression {
    let combinations = [
        Combination::Map,
        Combination::MapErr,
        Combination::AndThen,
        Combination::OrElse,
        Combination::Zip,
    ];
    let combination = choose(tc, &combinations);
    let first = number(tc, context.functions - 1);
    let second = number(tc, context.functions - 1);
    Expression::Combine(combination, first, second, handling(tc))
}

/// Generates an expression within another one.
fn operand(tc: &TestCase, context: &Context) -> Expression {
    let mut inner = context.clone();
    inner.depth = inner.depth.saturating_sub(1);
    expression(tc, &inner)
}

/// Generates the statements of a block within an expression.
fn nested(tc: &TestCase, context: &Context) -> Vec<Expression> {
    let length = number(tc, 2);
    (0..length).map(|_| operand(tc, context)).collect()
}
