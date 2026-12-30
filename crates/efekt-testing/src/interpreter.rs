//! What a program does, according to the reference of Rust and the documentation of the services.
//!
//! This is what the compiler is compared with, so it uses nothing of `efekt`. The tests compare it
//! with programs that run.

use std::fmt::Write as _;

use crate::Program;
use crate::program::{
    CONDITIONS, Combination, Expression, Handling, Hidden, LABELS, Operation, Pair, Target,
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
        let (execution, used) = execute(program, function, &script);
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

/// Runs a function, and returns how many decisions it needed.
fn execute(program: &Program, function: usize, script: &[bool]) -> (Execution, usize) {
    let mut machine = Machine {
        program,
        script,
        position: 0,
        trace: Vec::new(),
    };
    let outcome = match machine.call(function) {
        Ok(Ok(value)) => Outcome::Success(value),
        Ok(Err(error)) => Outcome::Failure(error),
        Err(Panicked) => Outcome::Panic,
    };
    let execution = Execution {
        outcome,
        trace: machine.trace,
        is_cut_off: machine.position > DECISIONS,
    };
    (execution, machine.position)
}

struct Panicked;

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

/// The elements of an array that an assignment changes.
const VARIABLES: [i64; 2] = [5, 9];

struct Machine<'a> {
    program: &'a Program,
    script: &'a [bool],
    position: usize,
    trace: Vec<usize>,
}

impl Machine<'_> {
    fn decide(&mut self) -> bool {
        let decision = self.script.get(self.position).copied();
        self.position += 1;
        decision.unwrap_or(false)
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
        if can_fail && self.decide() {
            Err(self.progress())
        } else {
            Ok(self.progress())
        }
    }

    fn call(&mut self, function: usize) -> Result<Result<i64, i64>, Panicked> {
        let mut total = 0;
        match self.statements(&self.program.functions[function], &mut total) {
            Ok(()) => Ok(Ok(total)),
            Err(Jump::Return(result)) => Ok(result),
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
            Expression::Call(function, handling) => handle(self.call(*function)?, *handling),
            Expression::Combine(combination, first, second, handling) => {
                handle(self.combine(*combination, *first, *second)?, *handling)
            }
            Expression::If(then, otherwise) => {
                let branch = if self.decide() { then } else { otherwise };
                self.evaluate(branch, total)
            }
            Expression::Lazy(is_and, left, right) => {
                let left = self.evaluate(left, total)? > 0;
                let is_decided = left != *is_and;
                let value = if is_decided {
                    left
                } else {
                    self.evaluate(right, total)? > 0
                };
                Ok(value.into())
            }
            Expression::LetChain(first, second, body) => {
                let first = self.evaluate(first, total)?;
                if first > 0 && self.evaluate(second, total)? > 0 {
                    Ok(first + self.evaluate(body, total)?)
                } else {
                    Ok(0)
                }
            }
            Expression::Match(value, guard, arms) => {
                let [first, second, third] = &**arms;
                let value = self.evaluate(value, total)?.rem_euclid(3);
                let arm = match value {
                    0 => first,
                    1 if self.evaluate(guard, total)? > 0 => second,
                    _ => third,
                };
                self.evaluate(arm, total)
            }
            Expression::LetElse(value, alternative) => {
                let value = self.evaluate(value, total)?;
                if value > 0 {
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
            Expression::Loop(..) | Expression::While(..) | Expression::For(..) => {
                self.repeat(expression, total)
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
            Expression::Wrap(_, value) => self.evaluate(value, total),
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
                let (index, value) = if *target == Target::Overloaded {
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

    fn repeat(&mut self, expression: &Expression, total: &mut i64) -> Result<i64, Jump> {
        match expression {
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
                    match self.evaluate(condition, total) {
                        Ok(value) if value > 0 => {}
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
                let name = label.map(|label| label.name);
                for _ in 0..*count {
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
