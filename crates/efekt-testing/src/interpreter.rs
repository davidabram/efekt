//! What a program does, according to the reference of Rust and the documentation of the services.
//!
//! This is what the compiler is compared with, so it uses nothing of `efekt`. The tests compare it
//! with programs that run.

use std::fmt::Write as _;

use crate::Program;
use crate::contract::{Contract, Notation};
use crate::program::{
    Access, Arm, Binding, CONDITIONS, Combination, Condition, Conversion, Declaration, Expression,
    Fallible, Handling, Hidden, LABELS, Operation, Pair, Part, Pattern, Range, Spelled, Spelling,
    Target, Wrapper,
};

/// How an execution ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The function returns a value.
    Success(i64),
    /// The function returns an error.
    Failure(i64),
    /// The function panics.
    Panic,
}

/// One execution of a program.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Execution {
    /// How it ends.
    pub outcome: Outcome,
    /// The effects that occur, as indices into [`LABEL_NAMES`](crate::program::LABEL_NAMES).
    pub trace: Vec<usize>,
    /// The number of effects so far whenever the execution waits, and could be dropped.
    pub suspensions: Vec<usize>,
    /// Whether it used all decisions of the script, and answered the others with no.
    pub is_cut_off: bool,
}

impl Execution {
    /// How often each effect occurs.
    #[must_use]
    pub fn counts(&self) -> [usize; LABELS] {
        let mut counts = [0; LABELS];
        for label in &self.trace {
            counts[*label] += 1;
        }
        counts
    }

    /// The execution as the programs print it.
    #[must_use]
    pub fn describe(&self) -> String {
        let mut text = match self.outcome {
            Outcome::Success(value) => format!("ok {value} "),
            Outcome::Failure(value) => format!("err {value} "),
            Outcome::Panic => "panic ".to_owned(),
        };
        for label in &self.trace {
            let _ = write!(text, "{label}");
        }
        for length in &self.suspensions {
            let _ = write!(text, " {length}");
        }
        text
    }
}

/// The executions of a program for different scripts.
#[derive(Clone, Debug)]
pub struct Executions {
    /// The executions, in the order in which the programs run them.
    pub all: Vec<Execution>,
    /// Whether there are no others.
    pub is_exhaustive: bool,
}

/// The number of executions that are tried at most.
pub const EXECUTIONS: usize = 256;

/// The number of decisions that differ between executions.
pub const DECISIONS: usize = 10;

/// Runs a function of a program with every script, up to the limits.
#[must_use]
pub fn explore(program: &Program, function: usize) -> Executions {
    let mut script = Vec::new();
    let mut all = Vec::new();
    loop {
        let (execution, used) = Machine::new(program, &script).run(function);
        script.truncate(used.min(DECISIONS));
        script.resize(used.min(DECISIONS), false);
        all.push(execution);
        while script.pop_if(|decision| *decision).is_some() {}
        let Some(last) = script.last_mut() else { break };
        *last = true;
        if all.len() == EXECUTIONS {
            return Executions {
                all,
                is_exhaustive: false,
            };
        }
    }
    let is_exhaustive = !all.iter().any(|execution| execution.is_cut_off);
    Executions { all, is_exhaustive }
}

/// What someone who reads a program does not know, so that it could also behave differently.
///
/// This explains why the compiler rejects a contract that no execution violates.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "someone can be ignorant of any combination of these"
)]
pub struct Ignorance {
    /// Another function does anything that its contract allows, and every operation can fail.
    pub calls: bool,
    /// Every condition can have either result, whatever the values are.
    pub conditions: bool,
    /// Every `for` has any number of iterations.
    pub loops: bool,
    /// Either operand of a compound assignment can come first, whatever its type is.
    pub orders: bool,
    /// A result that has been stored or changed can have either outcome. If the contract makes no
    /// difference between the outcomes, this holds for every pattern and for `Ok` and `Err` as well.
    pub outcomes: bool,
}

/// The number of executions that are imagined for each kind of ignorance.
const ATTEMPTS: u64 = 1_000;

/// The number of decisions in an imagined execution.
const LENGTH: usize = 64;

/// Runs the last function of a program as someone imagines it who does not know everything.
///
/// The scripts are random, but always the same. They are longer than those of [`explore`], so that they
/// also find what happens only after many decisions. Whoever knows everything imagines executions that
/// can really happen.
pub fn imagine(
    program: &Program,
    contracts: &[Contract],
    ignorance: Ignorance,
) -> impl Iterator<Item = Execution> {
    let mut random = Random(1);
    (0..ATTEMPTS).map(move |attempt| {
        let likelihood = [32, 128, 224][(attempt % 3) as usize];
        let script: [bool; LENGTH] = std::array::from_fn(|_| random.next() % 256 < likelihood);
        let machine = Machine {
            ignorance,
            contracts,
            ..Machine::new(program, &script)
        };
        machine.run(program.functions.len() - 1).0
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

struct Panicked;

/// A variable for a result.
#[derive(Clone, Copy)]
struct Local {
    id: usize,
    result: Result<i64, i64>,
    /// Whether nothing can change the variable, so that its outcome is always the same.
    is_constant: bool,
}

/// Why the evaluation of an expression ends without a value.
enum Jump {
    Break(Option<u8>, i64),
    Continue(Option<u8>),
    Return(Result<i64, i64>),
    Panic,
}

impl From<Panicked> for Jump {
    fn from(_: Panicked) -> Self {
        Self::Panic
    }
}

/// How many effects without a limit are imagined.
const UNLIMITED: usize = 100;

/// The elements of an array that an assignment changes.
const VARIABLES: [i64; 2] = [5, 9];

struct Machine<'a> {
    program: &'a Program,
    script: &'a [bool],
    position: usize,
    trace: Vec<usize>,
    suspensions: Vec<usize>,
    /// The variables of the loops around the current expression.
    variables: Vec<i64>,
    /// The values that the patterns around the current expression bind.
    values: Vec<i64>,
    /// The results that are stored around the current expression.
    results: Vec<Result<i64, i64>>,
    /// The variables around the current expression.
    locals: Vec<Local>,
    ignorance: Ignorance,
    /// The contracts of the functions, if [`Ignorance::calls`] is set.
    contracts: &'a [Contract],
}

impl<'a> Machine<'a> {
    fn new(program: &'a Program, script: &'a [bool]) -> Self {
        Self {
            program,
            script,
            position: 0,
            trace: Vec::new(),
            suspensions: Vec::new(),
            variables: Vec::new(),
            values: Vec::new(),
            results: Vec::new(),
            locals: Vec::new(),
            ignorance: Ignorance::default(),
            contracts: &[],
        }
    }

    /// Runs a function, and returns how many decisions it needed.
    fn run(mut self, function: usize) -> (Execution, usize) {
        let outcome = match self.start(function) {
            Ok(Ok(value)) => Outcome::Success(value),
            Ok(Err(error)) => Outcome::Failure(error),
            Err(Panicked) => Outcome::Panic,
        };
        let execution = Execution {
            outcome,
            trace: self.trace,
            suspensions: self.suspensions,
            is_cut_off: self.position > DECISIONS,
        };
        (execution, self.position)
    }

    fn decide(&mut self) -> bool {
        let decision = self.script.get(self.position).copied();
        self.position += 1;
        decision.unwrap_or(false)
    }

    /// The result of a condition, unless it could be any.
    fn test(&mut self, result: bool) -> bool {
        if self.ignorance.conditions {
            self.decide()
        } else {
            result
        }
    }

    /// The number of effects so far, which operations return.
    fn progress(&self) -> i64 {
        i64::try_from(self.trace.len()).unwrap_or(i64::MAX)
    }

    fn operate(&mut self, operation: Operation) -> Result<i64, i64> {
        let (effects, can_fail): (&[usize], bool) = match operation {
            Operation::Read => (&[0], true),
            Operation::Write => (&[1], true),
            Operation::Fetch => (&[2], true),
            Operation::Send => (&[3], false),
            Operation::Synchronize => (&[0, 0, 1], true),
            Operation::Cached if self.decide() => (&[0], false),
            Operation::Cached | Operation::Flush => (&[], false),
        };
        self.trace.extend(effects);
        self.suspensions.push(self.trace.len());
        if (can_fail || self.ignorance.calls) && self.decide() {
            Err(self.progress())
        } else {
            Ok(self.progress())
        }
    }

    fn call(&mut self, function: usize) -> Result<Result<i64, i64>, Panicked> {
        if !self.ignorance.calls {
            return self.start(function);
        }
        let is_greatest: [bool; LABELS] = std::array::from_fn(|_| self.decide());
        let value = i64::from(self.decide()) + i64::from(self.decide());
        let result = if self.decide() { Err(value) } else { Ok(value) };
        let contract = &self.contracts[function];
        let bounds = match result {
            Ok(_) => &contract.success,
            Err(_) => &contract.failure,
        };
        for (label, (bound, is_greatest)) in bounds.iter().zip(is_greatest).enumerate() {
            let (least, greatest) = bound.range();
            let count = if is_greatest {
                greatest.min(least + UNLIMITED)
            } else {
                least
            };
            self.trace.extend(std::iter::repeat_n(label, count));
        }
        Ok(result)
    }

    fn start(&mut self, function: usize) -> Result<Result<i64, i64>, Panicked> {
        let mut total = 0;
        let variables = std::mem::take(&mut self.variables);
        let values = std::mem::take(&mut self.values);
        let results = std::mem::take(&mut self.results);
        let locals = std::mem::take(&mut self.locals);
        let result = self.statements(&self.program.functions[function], &mut total);
        let result = result.and_then(|()| match self.program.result(function) {
            Some(result) => self.resolve(result, &mut total),
            None => Ok(Ok(total)),
        });
        self.variables = variables;
        self.values = values;
        self.results = results;
        self.locals = locals;
        match result {
            Ok(result) | Err(Jump::Return(result)) => Ok(result),
            Err(Jump::Panic) => Err(Panicked),
            Err(Jump::Break(..) | Jump::Continue(_)) => {
                unreachable!("the generator only refers to scopes that exist")
            }
        }
    }

    fn combine(
        &mut self,
        combination: Combination,
        first: usize,
        second: usize,
    ) -> Result<Result<i64, i64>, Panicked> {
        let result = self.call(first)?;
        Ok(match (combination, result) {
            (Combination::Map, result) => result.map(|value| value + 1),
            (Combination::MapErr, result) => result.map_err(|error| error + 1),
            (Combination::AndThen, Ok(value)) => self.call(second)?.map(|other| value + other),
            (Combination::OrElse, Err(error)) => self.call(second)?.map(|other| error + other),
            (Combination::Zip, Ok(value)) => self.call(second)?.map(|other| value * 2 + other),
            (_, result) => result,
        })
    }

    /// Whether the function knows what `Ok` and `Err` are.
    fn knows_names(&self) -> bool {
        let contract = self.contracts.last();
        contract.is_none_or(|contract| contract.notation != Notation::Flat)
    }

    /// The outcome of a result, unless it could be any.
    fn doubt(&mut self, result: Result<i64, i64>) -> Result<i64, i64> {
        if self.ignorance.outcomes && self.decide() {
            flip(result)
        } else {
            result
        }
    }

    fn convert(&mut self, conversion: Conversion, result: Result<i64, i64>) -> Result<i64, i64> {
        let check = |value: i64| {
            if value % 2 == 0 {
                Ok(value)
            } else {
                Err(value)
            }
        };
        match conversion {
            Conversion::Map => result.map(|value| value + 1),
            Conversion::MapErr => result.map_err(|error| error + 1),
            Conversion::Inspect => result,
            Conversion::AndThen => self.doubt(result.and_then(check)),
            Conversion::OrElse => self.doubt(result.or_else(check)),
            Conversion::Same | Conversion::Macro | Conversion::Braces => self.doubt(result),
            Conversion::Flip | Conversion::Hijack => self.doubt(flip(result)),
        }
    }

    /// The variable with this identity.
    fn local(&mut self, id: usize) -> &mut Local {
        let mut locals = self.locals.iter_mut();
        let local = locals.rfind(|local| local.id == id);
        local.expect("the generator only refers to variables that exist")
    }

    /// Evaluates what follows the introduction of a variable.
    fn bind<V>(
        &mut self,
        binding: &Binding,
        value: &Fallible,
        statements: &[Expression],
        total: &mut i64,
        evaluate: impl FnOnce(&mut Self, &mut i64) -> Result<V, Jump>,
    ) -> Result<V, Jump> {
        let result = self.resolve(value, total)?;
        let is_flipped = binding
            .flipped
            .is_some_and(|condition| CONDITIONS[condition].1);
        let is_followed = match (binding.declaration, value) {
            (Declaration::Plain | Declaration::Typed | Declaration::Borrowed, _) => true,
            (Declaration::Arm | Declaration::Condition, Fallible::Local(id, _)) => {
                !statements.is_empty() && self.local(*id).is_constant
            }
            _ => false,
        };
        let depth = self.locals.len();
        self.locals.push(Local {
            id: binding.id,
            result: if is_flipped { flip(result) } else { result },
            is_constant: is_followed && binding.flipped.is_none(),
        });
        let value = self
            .statements(statements, total)
            .and_then(|()| evaluate(self, total));
        self.locals.truncate(depth);
        value
    }

    /// Evaluates an expression whose value is a `Result`.
    fn resolve(
        &mut self,
        expression: &Fallible,
        total: &mut i64,
    ) -> Result<Result<i64, i64>, Jump> {
        match expression {
            Fallible::Operate(operation) => Ok(self.operate(*operation)),
            Fallible::Call(function) | Fallible::Pass(function) => Ok(self.call(*function)?),
            Fallible::Combine(combination, first, second) => {
                Ok(self.combine(*combination, *first, *second)?)
            }
            Fallible::Construct(spelled, is_success, value) => {
                let value = self.evaluate(value, total)?;
                let result = if *is_success { Ok(value) } else { Err(value) };
                Ok(match spelled {
                    Spelled::Short | Spelled::Enum | Spelled::Core | Spelled::Std
                        if self.knows_names() =>
                    {
                        result
                    }
                    _ => self.doubt(result),
                })
            }
            Fallible::Match(value, arms) => {
                let value = self.resolve(value, total)?;
                self.select(value, arms, total, Self::resolve)
            }
            Fallible::If(condition, then, otherwise) => {
                let is_met = self.is_met(condition, total)?;
                self.resolve(if is_met { then } else { otherwise }, total)
            }
            Fallible::Early(condition, then, otherwise) => {
                let is_met = self.is_met(condition, total)?;
                let result = self.resolve(if is_met { then } else { otherwise }, total)?;
                Ok(self.doubt(result))
            }
            Fallible::Block(statements, value) => {
                self.statements(statements, total)?;
                self.resolve(value, total)
            }
            Fallible::Store(result, statements, value) => {
                let result = self.resolve(result, total)?;
                let depth = self.results.len();
                self.results.push(result);
                let value = self
                    .statements(statements, total)
                    .and_then(|()| self.resolve(value, total));
                self.results.truncate(depth);
                value
            }
            Fallible::Stored => {
                let result = self.results.last().copied();
                Ok(self.doubt(result.unwrap_or(Ok(0))))
            }
            Fallible::Convert(conversion, value) => {
                let result = self.resolve(value, total)?;
                Ok(self.convert(*conversion, result))
            }
            Fallible::Leave(jump) => match self.evaluate(jump, total) {
                Err(jump) => Err(jump),
                Ok(_) => unreachable!("the generator only uses expressions without a value"),
            },
            Fallible::Let(binding, result, statements, value) => {
                self.bind(binding, result, statements, total, |machine, total| {
                    machine.resolve(value, total)
                })
            }
            Fallible::Local(id, Access::Closure | Access::Tuple) => {
                let result = self.local(*id).result;
                Ok(self.doubt(result))
            }
            Fallible::Local(id, _) | Fallible::Borrow(id) => {
                let local = *self.local(*id);
                Ok(if local.is_constant {
                    local.result
                } else {
                    self.doubt(local.result)
                })
            }
            Fallible::Swap(id, value) => {
                let value = self.resolve(value, total)?;
                let result = std::mem::replace(&mut self.local(*id).result, value);
                Ok(self.doubt(result))
            }
        }
    }

    /// Evaluates the first arm that matches a result.
    fn select<T, V>(
        &mut self,
        result: Result<i64, i64>,
        arms: &[Arm<T>],
        total: &mut i64,
        evaluate: impl Fn(&mut Self, &T, &mut i64) -> Result<V, Jump>,
    ) -> Result<V, Jump> {
        let exists = |arm: &&Arm<T>| {
            arm.condition
                .is_none_or(|condition| CONDITIONS[condition].1)
        };
        let mut arms = arms.iter().filter(exists).peekable();
        while let Some(arm) = arms.next() {
            let Arm {
                pattern,
                guard,
                body,
                ..
            } = arm;
            let is_last = self.ignorance.outcomes && arms.peek().is_none();
            if !self.matches(*pattern, result) && !is_last {
                continue;
            }
            let (values, results) = (self.values.len(), self.results.len());
            self.values.push(result.unwrap_or_else(|error| error));
            self.results.push(result);
            if !matches!(
                pattern,
                Pattern::Variant(_, _, Part::Bound, _) | Pattern::Either
            ) {
                self.values.pop();
            }
            if !matches!(pattern, Pattern::Variant(_, _, _, true) | Pattern::Name) {
                self.results.pop();
            }
            let is_met = match guard {
                Some(guard) => self.is_positive(guard, total),
                None => Ok(true),
            };
            let value = match is_met {
                Ok(true) => Some(evaluate(self, body, total)),
                Ok(false) => None,
                Err(jump) => Some(Err(jump)),
            };
            self.values.truncate(values);
            self.results.truncate(results);
            if let Some(value) = value {
                return value;
            }
        }
        unreachable!("the generator only writes exhaustive arms")
    }

    /// Whether a pattern matches a result. Nobody has to know that who does not know the value.
    fn matches(&mut self, pattern: Pattern, result: Result<i64, i64>) -> bool {
        let Pattern::Variant(spelled, is_success, part, _) = pattern else {
            return true;
        };
        let result = match spelled {
            Spelled::Alias | Spelled::Renamed => self.doubt(result),
            _ if self.knows_names() => result,
            _ => self.doubt(result),
        };
        let value = match result {
            Ok(value) if is_success => value,
            Err(error) if !is_success => error,
            _ => return false,
        };
        match part {
            Part::Any | Part::Bound => true,
            Part::Few => self.test((0..=2).contains(&value)),
            Part::Constant => self.test(value == 1),
        }
    }

    fn statements(&mut self, statements: &[Expression], total: &mut i64) -> Result<(), Jump> {
        for statement in statements {
            let value = self.evaluate(statement, total)?;
            *total = (*total * 3 + value) % 1000;
        }
        Ok(())
    }

    /// Evaluates the body of a loop, and returns the value with which the loop ends if it does.
    fn iterate(
        &mut self,
        label: Option<u8>,
        statements: &[Expression],
        total: &mut i64,
    ) -> Result<Option<i64>, Jump> {
        match self.statements(statements, total) {
            Ok(()) => Ok(None),
            Err(Jump::Break(target, value)) if target.is_none() || target == label => {
                Ok(Some(value))
            }
            Err(Jump::Continue(target)) if target.is_none() || target == label => Ok(None),
            Err(jump) => Err(jump),
        }
    }

    #[expect(
        clippy::too_many_lines,
        reason = "there is one arm for each expression"
    )]
    fn evaluate(&mut self, expression: &Expression, total: &mut i64) -> Result<i64, Jump> {
        let handle = |result: Result<i64, i64>, handling| match (result, handling) {
            (Ok(value), _) => Ok(value),
            (Err(_), Handling::Ignore) => Ok(0),
            (Err(error), Handling::Propagate) => Err(Jump::Return(Err(error))),
        };
        match expression {
            Expression::Number(number) => Ok((*number).into()),
            Expression::Decide => Ok(self.decide().into()),
            Expression::Operate(operation, handling) => handle(self.operate(*operation), *handling),
            Expression::Discard(_) => Ok(0),
            Expression::Call(function, handling) | Expression::Pass(function, handling) => {
                handle(self.call(*function)?, *handling)
            }
            Expression::Combine(combination, first, second, handling) => {
                handle(self.combine(*combination, *first, *second)?, *handling)
            }
            Expression::If(then, otherwise) => {
                let branch = if self.decide() { then } else { otherwise };
                self.evaluate(branch, total)
            }
            Expression::Lazy(is_and, left, right) => {
                let left = self.is_positive(left, total)?;
                let is_decided = left != *is_and;
                let value = if is_decided {
                    left
                } else {
                    self.is_positive(right, total)?
                };
                Ok(value.into())
            }
            Expression::LetChain(first, second, body) => {
                let first = self.evaluate(first, total)?;
                if self.test(first > 0) && self.is_positive(second, total)? {
                    Ok(first + self.evaluate(body, total)?)
                } else {
                    Ok(0)
                }
            }
            Expression::Match(value, guard, arms) => {
                let [first, second, third] = &**arms;
                let value = self.evaluate(value, total)?.rem_euclid(3);
                let arm = if self.test(value == 0) {
                    first
                } else if self.test(value == 1) && self.is_positive(guard, total)? {
                    second
                } else {
                    third
                };
                self.evaluate(arm, total)
            }
            Expression::LetElse(value, alternative) => {
                let value = self.evaluate(value, total)?;
                if self.test(value > 0) {
                    return Ok(value);
                }
                let alternative = self.evaluate(alternative, total)?;
                Err(Jump::Return(Ok(alternative)))
            }
            Expression::Block(label, statements, value) => {
                let result = self
                    .statements(statements, total)
                    .and_then(|()| self.evaluate(value, total));
                match (result, label) {
                    (Err(Jump::Break(Some(target), value)), Some(label))
                        if target == label.name =>
                    {
                        Ok(value)
                    }
                    (result, _) => result,
                }
            }
            Expression::Loop(..)
            | Expression::While(..)
            | Expression::For(..)
            | Expression::Range(..)
            | Expression::Repeat(..)
            | Expression::Until(..) => self.repeat(expression, total),
            Expression::Variable => Ok(self.variables.last().copied().unwrap_or_default()),
            Expression::Bound => Ok(self.values.last().copied().unwrap_or_default()),
            Expression::Propagate(value) => match self.resolve(value, total)? {
                Ok(value) => Ok(value),
                Err(error) => Err(Jump::Return(Err(error))),
            },
            Expression::Ignore(value) => Ok(self.resolve(value, total)?.unwrap_or(0)),
            Expression::Exit(value) => {
                let result = self.resolve(value, total)?;
                Err(Jump::Return(result))
            }
            Expression::Judge(value, arms) => {
                let value = self.resolve(value, total)?;
                self.select(value, arms, total, Self::evaluate)
            }
            Expression::Require(spelled, is_success, part, value, alternative) => {
                let result = self.resolve(value, total)?;
                if self.matches(
                    Pattern::Variant(*spelled, *is_success, *part, false),
                    result,
                ) {
                    return Ok(match part {
                        Part::Bound => result.unwrap_or_else(|error| error),
                        Part::Any | Part::Few | Part::Constant => 0,
                    });
                }
                let alternative = self.resolve(alternative, total)?;
                Err(Jump::Return(alternative))
            }
            Expression::Let(binding, result, statements, value) => {
                self.bind(binding, result, statements, total, |machine, total| {
                    machine.evaluate(value, total)
                })
            }
            Expression::Set(id, _, value) => {
                let result = self.resolve(value, total)?;
                self.local(*id).result = result;
                Ok(0)
            }
            Expression::Replace(value) => {
                let result = self.resolve(value, total)?;
                if let Some(stored) = self.results.last_mut() {
                    *stored = result;
                }
                Ok(0)
            }
            Expression::Branch(condition, then, otherwise) => {
                let is_met = self.is_met(condition, total)?;
                self.evaluate(if is_met { then } else { otherwise }, total)
            }
            Expression::Break(label, value) => {
                let value = match value {
                    Some(value) => self.evaluate(value, total)?,
                    None => 0,
                };
                Err(Jump::Break(label.map(|label| label.name), value))
            }
            Expression::Continue(label) => Err(Jump::Continue(label.map(|label| label.name))),
            Expression::Return(is_success, value) => {
                let value = self.evaluate(value, total)?;
                Err(Jump::Return(if *is_success {
                    Ok(value)
                } else {
                    Err(value)
                }))
            }
            Expression::Panic => Err(Jump::Panic),
            Expression::Hidden(hidden) => match hidden {
                Hidden::Return => Err(Jump::Return(Ok(7))),
                Hidden::Propagate => Err(Jump::Return(Err(7))),
                Hidden::Break(_) => Err(Jump::Break(None, 0)),
                Hidden::Read => handle(self.operate(Operation::Read), Handling::Ignore),
            },
            Expression::Wrap(wrapper, value) => {
                if *wrapper == Wrapper::Condition && !self.test(true) {
                    return Ok(0);
                }
                let value = self.evaluate(value, total)?;
                if *wrapper == Wrapper::Propagation && !self.test(true) {
                    return Err(Jump::Return(Err(value)));
                }
                Ok(value)
            }
            Expression::Conditional(condition, value) => {
                let (_, exists) = CONDITIONS[*condition];
                if exists {
                    self.evaluate(value, total)
                } else {
                    Ok(0)
                }
            }
            Expression::Pair(pair, left, right) => {
                let left = self.evaluate(left, total)?;
                let right = self.evaluate(right, total)?;
                Ok(match pair {
                    Pair::Comparison => i64::from(left < right),
                    Pair::Index => left * 2 + i64::from(right % 2 != 0),
                    _ => left * 2 + right,
                })
            }
            Expression::Assign(index, value) => {
                let value = self.evaluate(value, total)?;
                let index = position(self.evaluate(index, total)?);
                let mut array = VARIABLES;
                array[index] = value;
                Ok(array[0] * 2 + array[1])
            }
            Expression::Compound(operator, target, index, value) => {
                let is_overloaded = if self.ignorance.orders {
                    self.decide()
                } else {
                    *target == Target::Overloaded
                };
                let (index, value) = if is_overloaded {
                    let index = self.evaluate(index, total)?;
                    (index, self.evaluate(value, total)?)
                } else {
                    let value = self.evaluate(value, total)?;
                    (self.evaluate(index, total)?, value)
                };
                let mut array = VARIABLES;
                let element = &mut array[position(index)];
                *element = apply(*operator, *element, value.rem_euclid(3) + 1);
                Ok(array[0] * 2 + array[1])
            }
        }
    }

    fn is_positive(&mut self, expression: &Expression, total: &mut i64) -> Result<bool, Jump> {
        let value = self.evaluate(expression, total)?;
        Ok(self.test(value > 0))
    }

    fn is_met(&mut self, condition: &Condition, total: &mut i64) -> Result<bool, Jump> {
        match condition {
            Condition::Decide => Ok(self.decide()),
            Condition::Known(value) => Ok(*value),
            Condition::Positive(value) | Condition::Let(value) => self.is_positive(value, total),
            Condition::Matches(pattern, value) | Condition::Test(_, pattern, value) => {
                let result = self.resolve(value, total)?;
                Ok(self.matches(*pattern, result))
            }
            Condition::Guarded(pattern, value, guard) => {
                let result = self.resolve(value, total)?;
                let is_met = self.matches(*pattern, result) && self.is_met(guard, total)?;
                Ok(self.test(is_met))
            }
            Condition::Succeeds(value) => {
                let result = self.resolve(value, total)?;
                Ok(self.inspect(value, result.is_ok()))
            }
            Condition::Fails(value) => {
                let result = self.resolve(value, total)?;
                Ok(self.inspect(value, result.is_err()))
            }
            Condition::Not(condition) => Ok(!self.is_met(condition, total)?),
            Condition::And(left, right) => {
                Ok(self.is_met(left, total)? && self.is_met(right, total)?)
            }
            Condition::Or(left, right) => {
                Ok(self.is_met(left, total)? || self.is_met(right, total)?)
            }
        }
    }

    /// The result of a method such as `is_ok`, which tells something only about a variable.
    fn inspect(&mut self, value: &Fallible, result: bool) -> bool {
        let is_variable = matches!(value, Fallible::Local(..) | Fallible::Borrow(_));
        if is_variable && self.knows_names() {
            result
        } else {
            self.test(result)
        }
    }

    /// The values of a range, or how someone imagines them who does not know their number.
    fn values(&mut self, range: Range) -> Vec<i64> {
        let end = match range.spelling {
            Spelling::Dependent => self.variables.last().copied().unwrap_or_default(),
            _ => range.end.into(),
        };
        let end = end + i64::from(range.is_inclusive);
        if self.ignorance.loops {
            let mut values = Vec::new();
            while self.decide() {
                values.push(values.len().try_into().unwrap_or_default());
            }
            return values;
        }
        let values = i64::from(range.start)..end;
        match range.spelling {
            Spelling::Reversed => values.rev().collect(),
            _ => values.collect(),
        }
    }

    fn repeat(&mut self, expression: &Expression, total: &mut i64) -> Result<i64, Jump> {
        match expression {
            Expression::Range(label, range, statements) => {
                let name = label.map(|label| label.name);
                for value in self.values(*range) {
                    self.variables.push(value);
                    let result = self.iterate(name, statements, total);
                    self.variables.pop();
                    if result?.is_some() {
                        break;
                    }
                }
                Ok(0)
            }
            Expression::Repeat(label, condition, statements) => {
                let name = label.map(|label| label.name);
                loop {
                    match self.is_met(condition, total) {
                        Ok(true) if self.decide() => {}
                        Ok(_) => break,
                        Err(Jump::Break(Some(target), _)) if Some(target) == name => break,
                        Err(Jump::Continue(Some(target))) if Some(target) == name => continue,
                        Err(jump) => return Err(jump),
                    }
                    if self.iterate(name, statements, total)?.is_some() {
                        break;
                    }
                }
                Ok(0)
            }
            Expression::Until(label, is_repeated, statements, value) => {
                let name = label.map(|label| label.name);
                loop {
                    let result = match self.statements(statements, total) {
                        Ok(()) if *is_repeated && self.decide() => continue,
                        Ok(()) => self.evaluate(value, total),
                        Err(jump) => Err(jump),
                    };
                    match result {
                        Ok(value) => return Ok(value),
                        Err(Jump::Break(target, value)) if target.is_none() || target == name => {
                            return Ok(value);
                        }
                        Err(Jump::Continue(target)) if target.is_none() || target == name => {}
                        Err(jump) => return Err(jump),
                    }
                }
            }
            Expression::Loop(label, statements) => {
                let name = label.map(|label| label.name);
                while self.decide() {
                    if let Some(value) = self.iterate(name, statements, total)? {
                        return Ok(value);
                    }
                }
                Ok(0)
            }
            Expression::While(label, condition, statements) => {
                let name = label.map(|label| label.name);
                while self.decide() {
                    match self.is_positive(condition, total) {
                        Ok(true) => {}
                        Ok(_) => break,
                        Err(Jump::Break(Some(target), _)) if Some(target) == name => break,
                        Err(Jump::Continue(Some(target))) if Some(target) == name => continue,
                        Err(jump) => return Err(jump),
                    }
                    if self.iterate(name, statements, total)?.is_some() {
                        break;
                    }
                }
                Ok(0)
            }
            Expression::For(label, count, statements) => {
                let range = Range {
                    start: 0,
                    end: i8::try_from(*count).unwrap_or(i8::MAX),
                    is_inclusive: false,
                    spelling: Spelling::Literal,
                };
                let name = label.map(|label| label.name);
                for _ in self.values(range) {
                    if self.iterate(name, statements, total)?.is_some() {
                        break;
                    }
                }
                Ok(0)
            }
            _ => unreachable!("this expression is no loop"),
        }
    }
}

fn flip(result: Result<i64, i64>) -> Result<i64, i64> {
    match result {
        Ok(value) => Err(value),
        Err(error) => Ok(error),
    }
}

fn position(index: i64) -> usize {
    usize::from(index % 2 != 0)
}

fn apply(operator: usize, left: i64, right: i64) -> i64 {
    match operator {
        0 => left + right,
        1 => left - right,
        2 => left * right,
        3 => left / right,
        4 => left % right,
        5 => left ^ right,
        6 => left & right,
        7 => left | right,
        8 => left << right,
        _ => left >> right,
    }
}
