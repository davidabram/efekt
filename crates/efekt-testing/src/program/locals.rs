//! Programs that keep results in variables.
//!
//! A variable has an identity, and expressions refer to that. The name is chosen on its own, so that
//! variables can share one. An expression only refers to variables that it can see under their names.

use hegel::TestCase;

use super::{
    Access, Arm, Binding, CONDITIONS, Condition, Context, Conversion, Declaration, Expression,
    Fallible, Handling, Kind, OPERATIONS, Operation, PATTERNS, Part, Pattern, SPELLED, Setting,
    Spelled, arms, choose, draw_part, fallible, flag, handling, label, number, operand,
};

/// What the programs are about, so that each of these can be measured on its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Topic {
    /// One variable that nothing can change, whose result is returned, inspected or propagated.
    Forwarding,
    /// Several results whose outcomes are unknown at the same time.
    Pending,
    /// Variables with the same names, and several variables for the same result.
    Names,
    /// Operations between the creation of a result and its inspection.
    Intervening,
    /// Variables within loops and around them.
    Loops,
    /// Conditions that depend on several results, some of them from outside of a loop.
    Combined,
    /// Variables that change, and other ways to use them that the compiler does not follow.
    Invalid,
    /// Everything at any place.
    Mixed,
}

/// Every topic, the simplest one first.
pub const TOPICS: [Topic; 8] = [
    Topic::Forwarding,
    Topic::Pending,
    Topic::Names,
    Topic::Intervening,
    Topic::Loops,
    Topic::Combined,
    Topic::Invalid,
    Topic::Mixed,
];

/// The number of names for variables.
const NAMES: usize = 3;

/// A variable that a statement around the current expression introduces.
#[derive(Clone, Copy)]
pub(super) struct Variable {
    id: usize,
    /// The name, and whether it is an argument of a macro.
    name: (u8, bool),
    is_mutable: bool,
}

impl Variable {
    /// Keeps the expression from changing this variable.
    pub fn freeze(&mut self) {
        self.is_mutable = false;
    }
}

impl Context {
    /// The variables that no other one with the same name hides.
    fn visible(&self) -> Vec<Variable> {
        let locals = self.locals.iter().enumerate();
        let visible = locals.filter(|(index, local)| {
            let mut inner = self.locals[index + 1..].iter();
            inner.all(|inner| inner.name != local.name)
        });
        visible.map(|(_, local)| *local).collect()
    }

    fn mutable(&self) -> Vec<Variable> {
        let visible = self.visible().into_iter();
        visible.filter(|local| local.is_mutable).collect()
    }

    fn topic(&self) -> Topic {
        match self.dialect {
            super::Dialect::Locals(topic) => topic,
            _ => Topic::Mixed,
        }
    }

    /// Introduces a variable for this value. Returns also the context in which it is visible.
    fn bind(&self, tc: &TestCase, value: &Fallible) -> (Binding, Self) {
        let topic = self.topic();
        let is_shared = matches!(topic, Topic::Names | Topic::Mixed);
        let id = self.locals.len();
        let name = if is_shared { number(tc, NAMES - 1) } else { id };
        let name = u8::try_from(name).unwrap_or_default();
        let changes = match value {
            Fallible::Local(id, _) => self.mutable().iter().any(|local| local.id == *id),
            _ => false,
        };
        let declaration = match (topic, number(tc, 15)) {
            (_, 9..=11) => Declaration::Typed,
            (_, 12 | 13) if !changes => Declaration::Borrowed,
            (Topic::Invalid, 0..=6) | (Topic::Mixed, 14) => Declaration::Mutable,
            (Topic::Invalid, 7) | (Topic::Mixed, 15) => {
                choose(tc, &[Declaration::Late, Declaration::Tuple])
            }
            (Topic::Forwarding | Topic::Names | Topic::Mixed, 8) => {
                choose(tc, &[Declaration::Arm, Declaration::Condition])
            }
            _ => Declaration::Plain,
        };
        let is_argument = topic == Topic::Names && number(tc, 7) >= 6;
        let is_flipped = matches!(topic, Topic::Invalid | Topic::Names) && number(tc, 7) == 7;
        let binding = Binding {
            id,
            name,
            is_argument,
            is_raw: number(tc, 7) == 7,
            declaration,
            is_flat: !flag(tc),
            flipped: is_flipped.then(|| number(tc, CONDITIONS.len() - 1)),
        };
        let mut inner = self.clone();
        inner.locals.push(Variable {
            id,
            name: (name, is_argument),
            is_mutable: declaration == Declaration::Mutable && binding.flipped.is_none(),
        });
        (binding, inner)
    }
}

fn access(tc: &TestCase, context: &Context) -> Access {
    let is_opaque = matches!(context.topic(), Topic::Invalid | Topic::Mixed) && number(tc, 7) == 7;
    if is_opaque {
        return choose(tc, &[Access::Closure, Access::Tuple]);
    }
    match number(tc, 11) {
        8 => Access::Raw,
        9 => Access::Parentheses,
        10 => Access::Block,
        11 => Access::Dereference,
        _ => Access::Plain,
    }
}

/// Generates an expression for one of the visible variables. There has to be one.
fn local(tc: &TestCase, context: &Context) -> Fallible {
    let mut visible = context.visible();
    visible.reverse();
    let id = choose(tc, &visible).id;
    Fallible::Local(id, access(tc, context))
}

/// Generates what a pattern can be compared with.
fn scrutinee(tc: &TestCase, context: &Context) -> Fallible {
    match local(tc, context) {
        Fallible::Local(id, Access::Plain) if number(tc, 2) == 2 => Fallible::Borrow(id),
        local => local,
    }
}

/// Generates a result that an operation creates.
fn source(tc: &TestCase, context: &Context) -> Fallible {
    let operate = || Fallible::Operate(choose(tc, &OPERATIONS));
    match number(tc, 9) {
        5..=7 if context.functions > 0 => Fallible::Call(number(tc, context.functions - 1)),
        8 => {
            let value = Box::new(Expression::Number(1));
            let constructed = Fallible::Construct(Spelled::Short, !flag(tc), value);
            let condition = if context.visible().is_empty() || flag(tc) {
                Condition::Decide
            } else {
                outcome(tc, context)
            };
            Fallible::If(
                Box::new(condition),
                Box::new(operate()),
                Box::new(constructed),
            )
        }
        9 => {
            let conversions = [Conversion::Map, Conversion::MapErr, Conversion::Inspect];
            Fallible::Convert(choose(tc, &conversions), Box::new(operate()))
        }
        _ => operate(),
    }
}

/// Generates a condition that depends on the outcome of a visible variable.
fn outcome(tc: &TestCase, context: &Context) -> Condition {
    let result = local(tc, context);
    let spelled = SPELLED[number(tc, PATTERNS - 1)];
    let part = match draw_part(tc) {
        Part::Bound => Part::Any,
        part => part,
    };
    match number(tc, 5) {
        0 | 1 => Condition::Succeeds(result),
        2 | 3 => Condition::Fails(result),
        4 => Condition::Not(Box::new(Condition::Succeeds(result))),
        _ => {
            let pattern = Pattern::Variant(spelled, !flag(tc), part, false);
            Condition::Test(!flag(tc), pattern, result)
        }
    }
}

/// Generates a condition of any kind, if there is a variable.
pub(super) fn condition(tc: &TestCase, context: &Context, allows_let: bool) -> Option<Condition> {
    if context.visible().is_empty() || flag(tc) {
        return None;
    }
    if !allows_let || flag(tc) {
        return Some(outcome(tc, context));
    }
    let part = choose(tc, &[Part::Any, Part::Few]);
    let pattern = Pattern::Variant(Spelled::Short, !flag(tc), part, false);
    Some(Condition::Matches(pattern, scrutinee(tc, context)))
}

/// Generates an expression that uses one of the visible variables. There has to be one.
fn consumer(tc: &TestCase, context: &Context) -> Expression {
    let part = || Box::new(operand(tc, context));
    match number(tc, 14) {
        0..=3 => Expression::Propagate(Box::new(local(tc, context))),
        4 | 5 => {
            let value = Box::new(scrutinee(tc, context));
            Expression::Judge(value, arms(tc, context, operand))
        }
        6 | 7 => {
            let condition = super::condition(tc, context, 1, true);
            Expression::Branch(Box::new(condition), part(), part())
        }
        8 | 9 => {
            let exit = Expression::Exit(Box::new(local(tc, context)));
            let condition = Box::new(outcome(tc, context));
            Expression::Branch(condition, Box::new(exit), Box::new(Expression::Number(0)))
        }
        10 => {
            let alternative = Box::new(local(tc, context));
            let value = Box::new(scrutinee(tc, context));
            Expression::Require(Spelled::Short, !flag(tc), draw_part(tc), value, alternative)
        }
        11..=13 => {
            let condition = Box::new(outcome(tc, context));
            let operation = Expression::Operate(choose(tc, &OPERATIONS), handling(tc));
            let nothing = Expression::Number(0);
            Expression::Branch(condition, Box::new(operation), Box::new(nothing))
        }
        _ => Expression::Ignore(Box::new(local(tc, context))),
    }
}

/// Generates a statement that can change one of the variables, if one of them can change.
fn change(tc: &TestCase, context: &Context) -> Option<Expression> {
    let mutable = context.mutable();
    if mutable.is_empty() {
        return None;
    }
    let settings = [
        Setting::Assignment,
        Setting::Pattern,
        Setting::Reference,
        Setting::Closure,
        Setting::Macro,
    ];
    let value = Box::new(fallible(tc, &shallow(context), false));
    let id = choose(tc, &mutable).id;
    Some(if number(tc, 5) == 5 {
        Expression::Ignore(Box::new(Fallible::Swap(id, value)))
    } else {
        Expression::Set(id, choose(tc, &settings), value)
    })
}

fn shallow(context: &Context) -> Context {
    let mut inner = context.clone();
    inner.depth = 0;
    inner
}

/// Generates an expression that only this dialect has, or nothing.
pub(super) fn expression(tc: &TestCase, context: &Context) -> Option<Expression> {
    let has_locals = !context.visible().is_empty();
    match number(tc, 9) {
        0..=3 if has_locals => {
            let mut inner = context.clone();
            inner.depth = inner.depth.min(1);
            Some(consumer(tc, &inner))
        }
        4 | 5 if context.depth > 0 && context.topic() == Topic::Mixed => {
            let mut inner = context.clone();
            inner.depth -= 1;
            let value = fallible(tc, &inner, false);
            let (binding, inner) = inner.bind(tc, &value);
            let statements = super::body(tc, &inner, 1);
            let end = Box::new(consumer(tc, &shallow(&inner)));
            Some(Expression::Let(binding, Box::new(value), statements, end))
        }
        6 => change(tc, context),
        _ => None,
    }
}

/// Generates a result that only this dialect has, or nothing.
pub(super) fn result(tc: &TestCase, context: &Context) -> Option<Fallible> {
    let has_locals = !context.visible().is_empty();
    match number(tc, 7) {
        0..=2 if has_locals => Some(local(tc, context)),
        3 | 4 if context.depth > 0 && context.topic() == Topic::Mixed => {
            let mut inner = context.clone();
            inner.depth -= 1;
            let value = fallible(tc, &inner, false);
            let (binding, inner) = inner.bind(tc, &value);
            let statements = super::body(tc, &inner, 1);
            let end = Box::new(fallible(tc, &inner, false));
            Some(Fallible::Let(binding, Box::new(value), statements, end))
        }
        5 => {
            let mutable = context.mutable();
            let value = || Box::new(fallible(tc, &shallow(&frozen(context)), false));
            (!mutable.is_empty()).then(|| Fallible::Swap(choose(tc, &mutable).id, value()))
        }
        _ => None,
    }
}

fn frozen(context: &Context) -> Context {
    let mut inner = context.clone();
    inner.locals.iter_mut().for_each(Variable::freeze);
    inner
}

/// Generates what a function returns after its last statement.
fn finish(tc: &TestCase, context: &Context) -> Fallible {
    let value = || Box::new(local(tc, context));
    match number(tc, 13) {
        0..=4 => *value(),
        5 | 6 => {
            let value = Expression::Propagate(value());
            Fallible::Construct(Spelled::Short, true, Box::new(value))
        }
        7 | 8 => {
            let variant =
                |is_success| Pattern::Variant(Spelled::Short, is_success, Part::Bound, false);
            let arms = [true, false].map(|is_success| {
                let value = Box::new(Expression::Bound);
                Arm {
                    condition: None,
                    pattern: variant(is_success),
                    guard: None,
                    body: Fallible::Construct(Spelled::Short, is_success, value),
                }
            });
            Fallible::Match(Box::new(scrutinee(tc, context)), arms.into())
        }
        9 => {
            let conversions = [
                Conversion::Map,
                Conversion::MapErr,
                Conversion::Inspect,
                Conversion::AndThen,
                Conversion::OrElse,
                Conversion::Flip,
            ];
            Fallible::Convert(choose(tc, &conversions), value())
        }
        10 => {
            let condition = Box::new(outcome(tc, context));
            Fallible::If(condition, value(), value())
        }
        11 => Fallible::Construct(Spelled::Short, true, Box::new(Expression::Number(1))),
        _ => fallible(tc, context, true),
    }
}

/// Generates a statement between the creation of a result and its inspection.
fn intervening(tc: &TestCase, context: &Context) -> Expression {
    match (context.topic(), number(tc, 3)) {
        (Topic::Intervening, 0..=2) => Expression::Operate(choose(tc, &OPERATIONS), handling(tc)),
        (Topic::Invalid, 0..=2) => {
            let change = change(tc, context);
            change.unwrap_or_else(|| consumer(tc, context))
        }
        _ => consumer(tc, context),
    }
}

/// Generates several variables, one after the other, and what follows them.
fn sequence(tc: &TestCase, context: &Context, length: usize) -> Fallible {
    let is_alias = context.topic() == Topic::Names && !context.visible().is_empty() && flag(tc);
    let value = if is_alias {
        local(tc, context)
    } else {
        source(tc, context)
    };
    let (binding, inner) = context.bind(tc, &value);
    let (statements, end) = if length > 1 {
        let is_separate = number(tc, 3) == 3;
        let statements = is_separate.then(|| intervening(tc, &inner));
        (
            statements.into_iter().collect(),
            sequence(tc, &inner, length - 1),
        )
    } else {
        let greatest = match context.topic() {
            Topic::Forwarding => 0,
            Topic::Pending => inner.locals.len(),
            _ => 2,
        };
        let statements = (0..number(tc, greatest)).map(|_| intervening(tc, &inner));
        (statements.collect(), finish(tc, &inner))
    };
    Fallible::Let(binding, Box::new(value), statements, Box::new(end))
}

/// Generates a loop, in which a result can be created in each iteration.
fn repetition(tc: &TestCase, context: &Context) -> Expression {
    let label = label(tc);
    let count = u8::try_from(1 + number(tc, 2)).unwrap_or_default();
    let inner = context.within(label, Kind::Iteration);
    let value = source(tc, &inner);
    let (binding, scope) = inner.bind(tc, &value);
    let statements = (0..number(tc, 1)).map(|_| consumer(tc, &scope)).collect();
    let end = Box::new(consumer(tc, &scope));
    let mut body = vec![Expression::Let(binding, Box::new(value), statements, end)];
    if number(tc, 3) == 3 {
        let operation = Expression::Operate(Operation::Read, Handling::Propagate);
        body.push(operation);
    }
    if !context.visible().is_empty() && flag(tc) {
        body.insert(number(tc, 1), consumer(tc, &inner));
    }
    Expression::For(label, count, body)
}

/// Generates a condition that depends on several outcomes.
fn combination(tc: &TestCase, context: &Context, depth: u8, allows_let: bool) -> Condition {
    let part = |allows_let: bool| {
        Box::new(match number(tc, 5) {
            5 if depth > 0 => combination(tc, context, depth - 1, allows_let),
            4 if allows_let => {
                let pattern = Pattern::Variant(Spelled::Short, !flag(tc), Part::Any, false);
                Condition::Matches(pattern, scrutinee(tc, context))
            }
            _ => outcome(tc, context),
        })
    };
    match number(tc, 6) {
        0..=2 => Condition::And(part(allows_let), part(allows_let)),
        3..=5 => Condition::Or(part(false), part(false)),
        _ => Condition::Not(Box::new(Condition::And(part(false), part(false)))),
    }
}

/// Generates a statement that does something only for certain outcomes of several results.
fn decision(tc: &TestCase, context: &Context) -> Expression {
    let mut targets = context.targets().into_iter();
    let innermost = targets.find_map(|(label, kind)| label.is_none().then_some(kind));
    let action = || {
        Box::new(match number(tc, 9) {
            4 | 5 => Expression::Exit(Box::new(local(tc, context))),
            6 | 7 if let Some(kind) = innermost => {
                if kind.needs_decision() || flag(tc) {
                    let value = kind.has_value().then(|| Box::new(Expression::Number(0)));
                    Expression::Break(None, value)
                } else {
                    Expression::Continue(None)
                }
            }
            8 => Expression::Propagate(Box::new(local(tc, context))),
            9 => consumer(tc, context),
            1..=3 => Expression::Operate(choose(tc, &OPERATIONS), handling(tc)),
            _ => Expression::Number(0),
        })
    };
    let condition = Box::new(combination(tc, context, 1, true));
    Expression::Branch(condition, action(), action())
}

/// Generates a loop whose iterations depend on their own results and on others.
fn decisions(tc: &TestCase, context: &Context, depth: u8) -> Expression {
    let label = label(tc);
    let choice = number(tc, 7);
    let kind = if choice == 7 {
        Kind::Endless
    } else {
        Kind::Iteration
    };
    let inner = context.within(label, kind);
    let value = source(tc, &inner);
    let (binding, scope) = inner.bind(tc, &value);
    let mut statements = vec![decision(tc, &scope)];
    if depth > 0 && number(tc, 3) == 3 {
        statements.push(decisions(tc, &scope, depth - 1));
    }
    let end = Box::new(if flag(tc) {
        consumer(tc, &scope)
    } else {
        Expression::Number(0)
    });
    let iteration = vec![Expression::Let(binding, Box::new(value), statements, end)];
    match choice {
        7 => Expression::Until(label, true, iteration, Box::new(Expression::Number(0))),
        6 => {
            let condition = combination(tc, context, 1, true);
            Expression::Repeat(label, Box::new(condition), iteration)
        }
        _ => {
            let count = u8::try_from(1 + number(tc, 2)).unwrap_or_default();
            Expression::For(label, count, iteration)
        }
    }
}

/// Generates several variables, a loop that depends on them, and what follows it.
fn combined(tc: &TestCase, context: &Context, length: usize) -> Fallible {
    let value = source(tc, context);
    let (binding, inner) = context.bind(tc, &value);
    let (statements, end) = if length > 1 {
        (Vec::new(), combined(tc, &inner, length - 1))
    } else {
        let mut statements = vec![decisions(tc, &inner, 1)];
        if flag(tc) {
            statements.push(decision(tc, &inner));
        }
        (statements, finish(tc, &inner))
    };
    Fallible::Let(binding, Box::new(value), statements, Box::new(end))
}

/// Generates the statements of a function, and what it returns.
pub(super) fn function(
    tc: &TestCase,
    context: &Context,
    topic: Topic,
) -> (Vec<Expression>, Option<Fallible>) {
    let mut context = context.clone();
    context.depth = if topic == Topic::Mixed { 2 } else { 1 };
    let length = |least, greatest| least + number(tc, greatest - least);
    let result = match topic {
        Topic::Forwarding => sequence(tc, &context, 1),
        Topic::Pending | Topic::Names => sequence(tc, &context, length(2, 4)),
        Topic::Intervening | Topic::Invalid => sequence(tc, &context, length(1, 2)),
        Topic::Loops if flag(tc) => {
            let value = source(tc, &context);
            let (binding, inner) = context.bind(tc, &value);
            let statements = vec![repetition(tc, &inner)];
            let end = Box::new(finish(tc, &inner));
            Fallible::Let(binding, Box::new(value), statements, end)
        }
        Topic::Loops => Fallible::Block(
            vec![repetition(tc, &context)],
            Box::new(source(tc, &context)),
        ),
        Topic::Combined => combined(tc, &context, length(1, 3)),
        Topic::Mixed => {
            let statements = super::body(tc, &context, 1);
            return (statements, Some(fallible(tc, &context, true)));
        }
    };
    (Vec::new(), Some(result))
}
