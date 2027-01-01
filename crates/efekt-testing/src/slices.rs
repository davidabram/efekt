//! Programs whose effects depend on the lengths of two slices.
//!
//! [`Function::run`] says what a function does for certain lengths. It uses nothing of `efekt`, and knows
//! each slice only by its length. The names of the variables are drawn independently of what they mean.

use std::fmt::{self, Write as _};

use hegel::{TestCase, generators as gs};

/// The names that parameters and variables have.
const NAMES: [&str; 4] = ["items", "others", "rest", "r#type"];

/// The greatest length that is tried for each slice.
pub const LENGTH: usize = 3;

/// The number of scripts that are tried for each pair of lengths.
pub const SCRIPTS: u64 = 40;

/// The number of effects.
pub const LABELS: usize = 2;

/// What the crates with functions begin with.
pub const DECLARATIONS: &str = "\
#![allow(warnings)]
use efekt::{effect, service};
pub struct Read;
pub struct Write;
#[service]
pub trait Store {
    #[emits(Read)]
    async fn read(&self) -> Result<(), ()>;
    #[emits(Write)]
    async fn write(&self) -> Result<(), ()>;
    #[emits()]
    fn decide(&self) -> bool;
}
pub fn second<A, B>(_: A, value: B) -> B { value }
";

/// What a crate that runs functions needs in addition.
pub const WORLD: &str = "\
use std::cell::{Cell, RefCell};
struct Script { seed: u64, position: Cell<u64>, trace: RefCell<String> }
impl Script {
    fn operate(&self, label: char) -> Result<(), ()> {
        self.trace.borrow_mut().push(label);
        if self.decide() { Err(()) } else { Ok(()) }
    }
}
impl Store for Script {
    async fn read(&self) -> Result<(), ()> { self.operate('0') }
    async fn write(&self) -> Result<(), ()> { self.operate('1') }
    fn decide(&self) -> bool {
        let position = self.position.replace(self.position.get() + 1);
        decide(self.seed, position)
    }
}
#[derive(efekt::Environment)]
struct World { #[provides(Store)] script: Script }
fn block_on<F: IntoFuture>(future: F) -> F::Output {
    let mut future = std::pin::pin!(future.into_future());
    let mut context = std::task::Context::from_waker(std::task::Waker::noop());
    loop {
        if let std::task::Poll::Ready(output) = future.as_mut().poll(&mut context) { return output; }
    }
}
";

/// Declares a function here and in the text of the programs, so that both make the same decisions.
macro_rules! shared {
    ($($tokens:tt)*) => {
        $($tokens)*

        /// The source of the function that answers every question in a script.
        pub const DECIDE: &str = stringify!($($tokens)*);
    };
}

shared! {
    const fn decide(seed: u64, position: u64) -> bool {
        match seed {
            0 => false,
            1 => true,
            _ => {
                let mixed = (seed * 1_000 + position).wrapping_mul(0x9e37_79b9_7f4a_7c15);
                let mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
                (mixed ^ (mixed >> 27)) % 8 < [1, 3, 6][(seed % 3) as usize]
            }
        }
    }
}

/// A slice that a new variable refers to.
#[derive(Clone, Copy, Debug)]
pub enum Value {
    /// The same as another variable.
    Name(usize),
    /// The same, with the type written out.
    Typed(usize),
    /// Everything but the first element.
    Tail(usize),
    /// One of two others.
    Either(usize, usize),
}

/// How a loop visits a slice.
#[derive(Clone, Copy, Debug)]
pub enum Visit {
    /// `for _ in items`
    Elements,
    /// `for _ in items.iter()`
    Iterator,
    /// `for _ in 0..items.len()`
    Indices,
    /// `for _ in items.iter().skip(1)`
    Skipping,
    /// `for _ in 1..items.len()`
    Others,
}

/// What a function does with the result of an operation.
#[derive(Clone, Copy, Debug)]
pub enum Handling {
    /// `let _ = operation.await;`
    Ignore,
    /// `operation.await?;`
    Propagate,
}

/// How a function calls the other one.
#[derive(Clone, Copy, Debug)]
pub enum Way {
    /// `helper(items, 0, others)`
    Direct,
    /// A function without `#[effect]` that states the same grade, but exchanges the arguments.
    Forwarded,
    /// A closure that exchanges the arguments.
    Closure,
    /// A function that returns its second argument, and has the same first one as the call.
    Returned,
}

impl Way {
    fn draw(tc: &TestCase) -> Self {
        match index(tc, 12) {
            0..4 => Self::Forwarded,
            4 => Self::Closure,
            5 => Self::Returned,
            _ => Self::Direct,
        }
    }

    /// The arguments that the other function receives.
    fn received(self, [first, second]: [usize; 2]) -> [usize; 2] {
        match self {
            Self::Direct => [first, second],
            Self::Forwarded | Self::Closure | Self::Returned => [second, first],
        }
    }

    /// Writes the call of the function with this path, and what has to come before it.
    fn render(self, [first, second]: [&str; 2], callee: &str) -> (String, String) {
        let exchanged = format!("{callee}({second}, 0, {first})");
        match self {
            Self::Direct => (String::new(), format!("{callee}({first}, 0, {second})")),
            Self::Forwarded => {
                let call = format!("{callee}_forwarded({first}, 0, {second})");
                (String::new(), call)
            }
            Self::Closure => (
                format!("let exchange = |first, second| {callee}(second, 0, first);\n"),
                format!("exchange({first}, {second})"),
            ),
            Self::Returned => (String::new(), format!("second({first}, {exchanged})")),
        }
    }
}

/// A part of a function.
#[derive(Clone, Debug)]
pub enum Statement {
    /// Performs the effect with this index.
    Operate(usize, Handling),
    /// Calls the other function.
    Call(Way, [usize; 2], Handling),
    /// Performs an effect, and continues differently after an error.
    Match(usize, Vec<Statement>, Vec<Statement>),
    /// Visits a slice.
    Each(Visit, usize, Vec<Statement>),
    /// Does something a fixed number of times.
    Repeat(usize, Vec<Statement>),
    /// Asks the script.
    Choose(Vec<Statement>, Vec<Statement>),
    /// Distinguishes empty slices.
    IfEmpty(usize, Vec<Statement>, Vec<Statement>),
    /// Introduces a variable.
    Bind(usize, Value),
    /// Gives two slices the names of each other.
    Exchange(usize, usize),
    /// Introduces a variable, if this is true. Otherwise, `#[cfg]` removes the statement.
    Conditional(bool, usize, usize),
    /// Introduces a variable, and then assigns another slice to it.
    Reassign(usize, usize, usize),
    /// Opens a scope.
    Block(Vec<Statement>),
    /// Leaves a loop. 0 is the innermost one.
    Break(usize),
    /// Goes on with the next iteration of a loop.
    Continue(usize),
    /// Returns from the function.
    Return(bool),
}

/// A function with two slices as parameters.
#[derive(Clone, Debug)]
pub struct Function {
    parameters: [usize; 2],
    statements: Vec<Statement>,
}

/// What a function does for certain lengths.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Execution {
    /// The lengths of both arguments.
    pub lengths: [usize; 2],
    /// Whether the function returns `Ok`.
    pub is_success: bool,
    /// The effects in their order.
    pub trace: String,
}

impl Execution {
    fn count(&self, label: usize) -> usize {
        let label = char::from(b"01"[label]);
        self.trace.chars().filter(|other| *other == label).count()
    }
}

fn index(tc: &TestCase, length: usize) -> usize {
    tc.draw_silent(gs::integers::<usize>().min_value(0).max_value(length - 1))
}

fn handling(tc: &TestCase) -> Handling {
    if tc.draw_silent(gs::booleans()) {
        Handling::Propagate
    } else {
        Handling::Ignore
    }
}

fn visit(tc: &TestCase, is_certain: bool) -> Visit {
    match index(tc, if is_certain { 6 } else { 8 }) {
        0..2 => Visit::Elements,
        2 | 3 => Visit::Iterator,
        4 | 5 => Visit::Indices,
        6 => Visit::Skipping,
        _ => Visit::Others,
    }
}

/// What is possible at some place in a function.
#[derive(Clone)]
struct Place {
    names: Vec<usize>,
    loops: usize,
    depth: usize,
    /// Whether the function can call the other one.
    ///
    /// The other one only uses slices whose lengths the compiler can know. Otherwise its contract would often
    /// be rejected, and nothing would be known about the function that calls it.
    can_call: bool,
}

impl Place {
    fn name(&self, tc: &TestCase) -> usize {
        self.names[index(tc, self.names.len())]
    }

    fn statements(&self, tc: &TestCase, is_loop: bool) -> Vec<Statement> {
        let mut place = self.clone();
        place.depth += 1;
        place.loops += usize::from(is_loop);
        let count = 1 + index(tc, if self.depth > 2 { 2 } else { 3 });
        (0..count).map(|_| place.statement(tc)).collect()
    }

    fn statement(&mut self, tc: &TestCase) -> Statement {
        let choices = if self.depth > 3 { 7 } else { 16 };
        self.choose(tc, index(tc, choices))
    }

    /// Generates names for slices, and then statements that use one of the names.
    ///
    /// A mistake about a name is only visible if nothing else decides about the contract.
    fn focused(&mut self, tc: &TestCase) -> Vec<Statement> {
        let count = 1 + index(tc, 2);
        let mut statements = Vec::new();
        for _ in 0..count {
            let names = index(tc, 3);
            statements.extend((0..names).map(|_| self.choose(tc, 3 + index(tc, 2))));
            statements.push(if self.can_call && index(tc, 3) > 0 {
                let latest = self.names[self.names.len() - 1];
                let arguments = match index(tc, 3) {
                    0 => [latest, self.name(tc)],
                    1 => [self.name(tc), latest],
                    _ => [self.name(tc), self.name(tc)],
                };
                Statement::Call(Way::draw(tc), arguments, handling(tc))
            } else {
                let body = vec![Statement::Operate(index(tc, LABELS), handling(tc))];
                Statement::Each(visit(tc, !self.can_call), self.name(tc), body)
            });
        }
        statements
    }

    fn choose(&mut self, tc: &TestCase, choice: usize) -> Statement {
        match choice {
            0 | 1 => Statement::Operate(index(tc, LABELS), handling(tc)),
            2 if self.can_call => {
                let arguments = [self.name(tc), self.name(tc)];
                Statement::Call(Way::draw(tc), arguments, handling(tc))
            }
            2 => Statement::Operate(0, Handling::Ignore),
            4 if self.can_call => {
                let (first, second) = (self.name(tc), self.name(tc));
                let name = index(tc, NAMES.len());
                self.names.push(name);
                Statement::Reassign(name, first, second)
            }
            3 | 4 if self.can_call && index(tc, 4) == 0 => {
                let (first, second) = (self.name(tc), self.name(tc));
                if first != second && tc.draw_silent(gs::booleans()) {
                    return Statement::Exchange(first, second);
                }
                let is_present = tc.draw_silent(gs::booleans());
                let name = if is_present {
                    index(tc, NAMES.len())
                } else {
                    second
                };
                self.names.push(name);
                Statement::Conditional(is_present, name, first)
            }
            3 | 4 => {
                let value = match index(tc, if self.can_call { 6 } else { 4 }) {
                    0..3 => Value::Name(self.name(tc)),
                    3 => Value::Typed(self.name(tc)),
                    4 => Value::Tail(self.name(tc)),
                    _ => Value::Either(self.name(tc), self.name(tc)),
                };
                let name = index(tc, NAMES.len());
                self.names.push(name);
                Statement::Bind(name, value)
            }
            5 if self.loops > 0 => {
                let target = index(tc, self.loops);
                if tc.draw_silent(gs::booleans()) {
                    Statement::Break(target)
                } else {
                    Statement::Continue(target)
                }
            }
            6 if self.depth > 1 => Statement::Return(tc.draw_silent(gs::booleans())),
            5 | 6 => Statement::Operate(1, Handling::Propagate),
            7..11 => Statement::Each(
                visit(tc, !self.can_call),
                self.name(tc),
                self.statements(tc, true),
            ),
            11 => Statement::Repeat(index(tc, 4), self.statements(tc, true)),
            12 => Statement::Choose(self.statements(tc, false), self.statements(tc, false)),
            13 => {
                let (then, otherwise) = (self.statements(tc, false), self.statements(tc, false));
                Statement::IfEmpty(self.name(tc), then, otherwise)
            }
            14 => {
                let (success, failure) = (self.statements(tc, false), self.statements(tc, false));
                Statement::Match(index(tc, LABELS), success, failure)
            }
            _ => Statement::Block(self.statements(tc, false)),
        }
    }
}

/// How a statement ends.
enum Flow {
    Next,
    Break(usize),
    Continue(usize),
    Return(bool),
}

struct Machine<'a> {
    callee: Option<&'a Function>,
    seed: u64,
    position: u64,
    trace: String,
}

impl Machine<'_> {
    fn decide(&mut self) -> bool {
        self.position += 1;
        decide(self.seed, self.position - 1)
    }

    fn operate(&mut self, label: usize) -> bool {
        self.trace.push(char::from(b"01"[label]));
        !self.decide()
    }

    fn call(&mut self, function: &Function, lengths: [usize; 2]) -> bool {
        let mut variables: Vec<_> = function.parameters.into_iter().zip(lengths).collect();
        match self.statements(&function.statements, &mut variables) {
            Flow::Next => true,
            Flow::Return(is_success) => is_success,
            Flow::Break(_) | Flow::Continue(_) => unreachable!("only loops contain jumps"),
        }
    }

    /// Runs statements in a scope of their own.
    fn statements(
        &mut self,
        statements: &[Statement],
        variables: &mut Vec<(usize, usize)>,
    ) -> Flow {
        let depth = variables.len();
        for statement in statements {
            let flow = self.statement(statement, variables);
            if !matches!(flow, Flow::Next) {
                variables.truncate(depth);
                return flow;
            }
        }
        variables.truncate(depth);
        Flow::Next
    }

    fn repeat(
        &mut self,
        count: usize,
        body: &[Statement],
        variables: &mut Vec<(usize, usize)>,
    ) -> Flow {
        for _ in 0..count {
            match self.statements(body, variables) {
                Flow::Next | Flow::Continue(0) => {}
                Flow::Break(0) => break,
                Flow::Break(target) => return Flow::Break(target - 1),
                Flow::Continue(target) => return Flow::Continue(target - 1),
                returned @ Flow::Return(_) => return returned,
            }
        }
        Flow::Next
    }

    fn statement(&mut self, statement: &Statement, variables: &mut Vec<(usize, usize)>) -> Flow {
        let known = variables.clone();
        let length = |name: usize| {
            let variable = known.iter().rfind(|(other, _)| *other == name);
            variable
                .expect("the generator only uses variables that exist")
                .1
        };
        let after = |is_success: bool, handling: &Handling| match handling {
            Handling::Propagate if !is_success => Flow::Return(false),
            Handling::Propagate | Handling::Ignore => Flow::Next,
        };
        match statement {
            Statement::Operate(label, handling) => after(self.operate(*label), handling),
            Statement::Call(way, arguments, handling) => {
                let callee = self.callee.expect("the generator knows whether it exists");
                after(
                    self.call(callee, way.received(*arguments).map(length)),
                    handling,
                )
            }
            Statement::Match(label, success, failure) => {
                let branch = if self.operate(*label) {
                    success
                } else {
                    failure
                };
                self.statements(branch, variables)
            }
            Statement::Each(visit, slice, body) => {
                let count = match visit {
                    Visit::Elements | Visit::Iterator | Visit::Indices => length(*slice),
                    Visit::Skipping | Visit::Others => length(*slice).saturating_sub(1),
                };
                self.repeat(count, body, variables)
            }
            Statement::Repeat(count, body) => self.repeat(*count, body, variables),
            Statement::Choose(then, otherwise) => {
                let branch = if self.decide() { then } else { otherwise };
                self.statements(branch, variables)
            }
            Statement::IfEmpty(slice, then, otherwise) => {
                let branch = if length(*slice) == 0 { then } else { otherwise };
                self.statements(branch, variables)
            }
            Statement::Bind(name, value) => {
                let value = match value {
                    Value::Name(slice) | Value::Typed(slice) => length(*slice),
                    Value::Tail(slice) => length(*slice).saturating_sub(1),
                    Value::Either(first, _) if self.decide() => length(*first),
                    Value::Either(_, second) => length(*second),
                };
                variables.push((*name, value));
                Flow::Next
            }
            Statement::Exchange(first, second) => {
                variables.extend([(*first, length(*second)), (*second, length(*first))]);
                Flow::Next
            }
            Statement::Conditional(is_present, name, slice) => {
                variables.extend(is_present.then(|| (*name, length(*slice))));
                Flow::Next
            }
            Statement::Reassign(name, first, second) => {
                let other = if second == name { first } else { second };
                variables.push((*name, length(*other)));
                Flow::Next
            }
            Statement::Block(statements) => self.statements(statements, variables),
            Statement::Break(target) => Flow::Break(*target),
            Statement::Continue(target) => Flow::Continue(*target),
            Statement::Return(is_success) => Flow::Return(*is_success),
        }
    }
}

impl Function {
    /// Generates a function that calls another one, or a smaller function that does not.
    #[must_use]
    pub fn draw(tc: &TestCase, can_call: bool) -> Self {
        let first = index(tc, NAMES.len());
        let second = (first + 1 + index(tc, NAMES.len() - 1)) % NAMES.len();
        let parameters = [first, second];
        let mut place = Place {
            names: parameters.to_vec(),
            loops: 0,
            depth: if can_call { 0 } else { 2 },
            can_call,
        };
        let statements = if tc.draw_silent(gs::booleans()) {
            place.focused(tc)
        } else {
            place.statements(tc, false)
        };
        Self {
            parameters,
            statements,
        }
    }

    /// Runs the function with every script for all small lengths.
    #[must_use]
    pub fn run(&self, callee: Option<&Self>) -> Vec<Execution> {
        let lengths =
            (0..=LENGTH).flat_map(|first| (0..=LENGTH).map(move |second| [first, second]));
        let scripts = lengths.flat_map(|lengths| (0..SCRIPTS).map(move |seed| (lengths, seed)));
        let executions = scripts.map(|(lengths, seed)| {
            let mut machine = Machine {
                callee,
                seed,
                position: 0,
                trace: String::new(),
            };
            let is_success = machine.call(self, lengths);
            Execution {
                lengths,
                is_success,
                trace: machine.trace,
            }
        });
        executions.collect()
    }

    /// Writes the function in Rust. `callee` is the path of the other one.
    #[must_use]
    pub fn render(&self, name: &str, contract: &Contract, callee: &str) -> String {
        let [first, second] = self.parameters.map(|name| NAMES[name]);
        let contract = contract.render([first, second]);
        let mut source = format!(
            "#[effect] #[requires(Store)] #[effects({contract})]\n\
             pub async fn {name}({first}: &[u64], _: u8, {second}: &[u64]) -> Result<(), ()> {{\n"
        );
        statements(&self.statements, callee, 0, &mut source);
        source.push_str("Ok(())\n}\n");
        source
    }
}

/// Writes a function that states the contract of another one in its signature, but exchanges the arguments.
#[must_use]
pub fn forwarding(name: &str, contract: &Contract) -> String {
    let grade = contract.grade();
    format!(
        "pub fn {name}_forwarded<'a, R: HasStore>(first: &'a [u64], number: u8, second: &'a [u64])\n\
         -> efekt::Effect<impl efekt::Computation<R, Output = (), Error = (), Grade = {grade}>> {{\n\
         {name}(second, number, first)\n}}\n"
    )
}

fn statements(list: &[Statement], callee: &str, loops: usize, source: &mut String) {
    for item in list {
        statement(item, callee, loops, source);
    }
}

fn statement(item: &Statement, callee: &str, loops: usize, source: &mut String) {
    const METHODS: [&str; LABELS] = ["read", "write"];
    let perform = |operation: &str, handling: &Handling| match handling {
        Handling::Ignore => format!("let _ = {operation}.await;\n"),
        Handling::Propagate => format!("{operation}.await?;\n"),
    };
    let block = |list: &[Statement], loops: usize| {
        let mut source = "{\n".to_owned();
        statements(list, callee, loops, &mut source);
        source + "}"
    };
    let text = match item {
        Statement::Operate(label, handling) => {
            perform(&format!("env.store().{}()", METHODS[*label]), handling)
        }
        Statement::Call(way, arguments, handling) => {
            let (preparation, call) = way.render(arguments.map(|name| NAMES[name]), callee);
            preparation + &perform(&call, handling)
        }
        Statement::Match(label, success, failure) => format!(
            "match env.store().{}().await {{\nOk(()) => {}\nErr(()) => {}\n}}\n",
            METHODS[*label],
            block(success, loops),
            block(failure, loops),
        ),
        Statement::Each(visit, slice, body) => {
            let slice = NAMES[*slice];
            let iterator = match visit {
                Visit::Elements => slice.to_owned(),
                Visit::Iterator => format!("{slice}.iter()"),
                Visit::Indices => format!("0..{slice}.len()"),
                Visit::Skipping => format!("{slice}.iter().skip(1)"),
                Visit::Others => format!("1..{slice}.len()"),
            };
            format!(
                "'l{loops}: for _ in {iterator} {}\n",
                block(body, loops + 1)
            )
        }
        Statement::Repeat(count, body) => {
            format!(
                "'l{loops}: for _ in 0..{count} {}\n",
                block(body, loops + 1)
            )
        }
        Statement::Choose(then, otherwise) => format!(
            "if env.store().decide() {} else {}\n",
            block(then, loops),
            block(otherwise, loops),
        ),
        Statement::IfEmpty(slice, then, otherwise) => format!(
            "if {}.is_empty() {} else {}\n",
            NAMES[*slice],
            block(then, loops),
            block(otherwise, loops),
        ),
        Statement::Bind(name, value) => {
            let (ty, value) = match value {
                Value::Name(slice) => ("", NAMES[*slice].to_owned()),
                Value::Typed(slice) => (": &[_]", NAMES[*slice].to_owned()),
                Value::Tail(slice) => ("", format!("&{0}[{0}.len().min(1)..]", NAMES[*slice])),
                Value::Either(first, second) => {
                    let (first, second) = (NAMES[*first], NAMES[*second]);
                    let choice =
                        format!("if env.store().decide() {{ {first} }} else {{ {second} }}");
                    ("", choice)
                }
            };
            format!("let {}{ty} = {value};\n", NAMES[*name])
        }
        Statement::Exchange(first, second) => {
            let [first, second] = [first, second].map(|name| NAMES[*name]);
            format!("let ({first}, {second}) = ({second}, {first});\n")
        }
        Statement::Conditional(is_present, name, slice) => {
            let condition = if *is_present { "all" } else { "any" };
            let [name, slice] = [name, slice].map(|name| NAMES[*name]);
            format!("#[cfg({condition}())]\nlet {name} = {slice};\n")
        }
        Statement::Reassign(name, first, second) => {
            let [name, first, second] = [name, first, second].map(|name| NAMES[*name]);
            format!("let mut {name} = {first};\n{name} = {second};\n")
        }
        Statement::Block(body) => block(body, loops) + "\n",
        Statement::Break(target) => format!("break 'l{};\n", loops - 1 - target),
        Statement::Continue(target) => format!("continue 'l{};\n", loops - 1 - target),
        Statement::Return(true) => "return Ok(());\n".to_owned(),
        Statement::Return(false) => "return Err(());\n".to_owned(),
    };
    source.push_str(&text);
}

/// A number that depends on two lengths.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Number {
    /// What does not depend on them.
    pub constant: usize,
    /// How often each length counts.
    pub factors: [usize; 2],
}

impl Number {
    fn value(self, [first, second]: [usize; 2]) -> usize {
        self.constant + self.factors[0] * first + self.factors[1] * second
    }

    /// Whether this is at most the other number for all lengths.
    #[must_use]
    pub fn is_at_most(self, other: Self) -> bool {
        self.constant <= other.constant
            && self.factors[0] <= other.factors[0]
            && self.factors[1] <= other.factors[1]
    }

    fn parts(&mut self) -> [&mut usize; 3] {
        let [first, second] = &mut self.factors;
        [&mut self.constant, first, second]
    }

    /// Writes the type that stands for the number. `last` is the last slice that the contract depends on.
    fn to_type(self, last: usize) -> String {
        let digits = |number: usize| {
            let digits = number.to_string();
            let digits = digits
                .chars()
                .map(|digit| format!("efekt::grade::Times<{digit}"));
            let count = number.to_string().len();
            digits.rev().collect::<Vec<_>>().join(", ") + &">".repeat(count)
        };
        let constant = digits(self.constant);
        if self.factors == [0; 2] {
            return constant;
        }
        let factors = [self.factors[0], 0, self.factors[1]];
        let terms = (0..=2 * last).rfold("()".to_owned(), |rest, position| {
            let factor = digits(factors[position]);
            format!("efekt::grade::Each<efekt::grade::Argument<{position}>, {factor}, {rest}>")
        });
        format!("efekt::grade::Linear<{constant}, {terms}>")
    }

    /// Writes the number in a way that depends on `spelling`.
    #[must_use]
    pub fn render(self, names: [&str; 2], spelling: usize) -> String {
        let term = |index: usize| {
            let (factor, name) = (self.factors[index], names[index]);
            match (factor, spelling % 3) {
                (0, _) => None,
                (1, 0) => Some(format!("{name}.len()")),
                (2, 0) => Some(format!("{name}.len() + {name}.len()")),
                (_, 1) => Some(format!("({factor} * {name}.len())")),
                _ => Some(format!("{name}.len() * {factor}")),
            }
        };
        let constant = (self.constant > 0).then(|| match (self.constant, spelling % 2) {
            (constant @ 2.., 1) => format!("1 + {}", constant - 1),
            (constant, _) => constant.to_string(),
        });
        let mut terms: Vec<_> = [constant, term(0), term(1)].into_iter().flatten().collect();
        if terms.is_empty() {
            terms.push("0".to_owned());
        }
        let first = spelling % terms.len();
        terms.rotate_left(first);
        terms.join(" + ")
    }
}

/// How often an effect occurs.
#[derive(Clone, Copy, Debug)]
pub enum Bound {
    /// Exactly this number of times.
    Exactly(Number),
    /// At most this number of times.
    AtMost(Number),
    /// At least this number of times.
    AtLeast(Number),
    /// Any number of times.
    Unlimited,
}

impl Bound {
    fn allows(self, count: usize, lengths: [usize; 2]) -> bool {
        match self {
            Self::Exactly(number) => count == number.value(lengths),
            Self::AtMost(number) => count <= number.value(lengths),
            Self::AtLeast(number) => count >= number.value(lengths),
            Self::Unlimited => true,
        }
    }

    fn number(self) -> Number {
        match self {
            Self::Exactly(number) | Self::AtMost(number) | Self::AtLeast(number) => number,
            Self::Unlimited => Number::default(),
        }
    }

    fn to_type(self, last: usize) -> String {
        let name = match self {
            Self::Exactly(_) => "Exactly",
            Self::AtMost(_) => "AtMost",
            Self::AtLeast(_) => "AtLeast",
            Self::Unlimited => return "efekt::grade::Unlimited".to_owned(),
        };
        format!("efekt::grade::{name}<{}>", self.number().to_type(last))
    }

    /// Writes the bound in a way that depends on `spelling`.
    #[must_use]
    pub fn render(self, names: [&str; 2], spelling: usize) -> String {
        let (name, number) = match self {
            Self::Exactly(number) => ("exactly", number),
            Self::AtMost(number) => ("at_most", number),
            Self::AtLeast(number) => ("at_least", number),
            Self::Unlimited => return "unlimited".to_owned(),
        };
        format!("{name}({})", number.render(names, spelling))
    }
}

/// How often each effect occurs.
#[derive(Clone, Debug)]
pub struct Contract {
    /// The bounds if the function returns `Ok`, and if it returns `Err`.
    bounds: [[Bound; LABELS]; 2],
    /// Whether the contract states the bounds for each outcome.
    is_split: bool,
    spelling: usize,
}

/// The narrowest numbers around what was observed.
///
/// A number may have to be wider than every observation, because it is a sum.
fn around(observed: &[([usize; 2], usize)]) -> (Number, Number) {
    let counts = |lengths: [usize; 2]| {
        let counts = observed.iter().filter(move |(other, _)| *other == lengths);
        counts.map(|(_, count)| *count)
    };
    let along = |axis: usize, length: usize| {
        let mut lengths = [0; 2];
        lengths[axis] = length;
        lengths
    };
    let constant = |constant: Option<usize>| Number {
        constant: constant.unwrap_or(0),
        factors: [0; 2],
    };
    let mut greatest = constant(counts([0; 2]).max());
    let mut least = constant(observed.iter().map(|(_, count)| *count).min());
    for axis in 0..2 {
        for length in 1..=LENGTH {
            let most = counts(along(axis, length)).max().unwrap_or(0);
            let factor = most.saturating_sub(greatest.constant).div_ceil(length);
            greatest.factors[axis] = greatest.factors[axis].max(factor);
        }
        let factors = (1..=LENGTH).filter_map(|length| {
            let fewest = counts(along(axis, length)).min()?;
            Some((fewest - least.constant) / length)
        });
        least.factors[axis] = factors.min().unwrap_or(0);
    }
    while let Some((lengths, _)) = observed
        .iter()
        .find(|(lengths, count)| *count > greatest.value(*lengths))
    {
        let axis = usize::from(lengths[1] > lengths[0]);
        greatest.factors[axis] += 1;
    }
    while observed
        .iter()
        .any(|(lengths, count)| *count < least.value(*lengths))
    {
        let axis = usize::from(least.factors[1] > least.factors[0]);
        least.factors[axis] -= 1;
    }
    (least, greatest)
}

impl Contract {
    /// Generates the contract of a helper, which is as narrow as possible for most effects.
    #[must_use]
    pub fn around(tc: &TestCase, executions: &[Execution]) -> Self {
        let is_split = tc.draw_silent(gs::booleans());
        let spelling = index(tc, 6);
        let bound = |outcome: usize, label: usize| {
            let (least, greatest) = Self::observed(executions, is_split.then_some(outcome), label);
            match index(tc, 6) {
                0 => Bound::Unlimited,
                1 => Bound::AtLeast(least),
                _ if least == greatest => Bound::Exactly(least),
                _ => Bound::AtMost(greatest),
            }
        };
        let success = [bound(0, 0), bound(0, 1)];
        let bounds = [
            success,
            if is_split {
                [bound(1, 0), bound(1, 1)]
            } else {
                success
            },
        ];
        Self {
            bounds,
            is_split,
            spelling,
        }
    }

    fn observed(
        executions: &[Execution],
        outcome: Option<usize>,
        label: usize,
    ) -> (Number, Number) {
        let is_relevant = |execution: &&Execution| {
            outcome.is_none_or(|outcome| execution.is_success == (outcome == 0))
        };
        let observed = executions.iter().filter(is_relevant);
        let observed = observed.map(|execution| (execution.lengths, execution.count(label)));
        around(&observed.collect::<Vec<_>>())
    }

    /// Generates a contract that restricts one effect, usually a little too much.
    #[must_use]
    pub fn draw(tc: &TestCase, executions: &[Execution]) -> Self {
        let (label, outcome) = (index(tc, LABELS), index(tc, 3).checked_sub(1));
        let (mut least, mut greatest) = Self::observed(executions, outcome, label);
        let (part, change) = (index(tc, 3), index(tc, 5));
        match change {
            0 => {}
            1 | 2 => {
                least.factors.reverse();
                greatest.factors.reverse();
            }
            _ => {
                *least.parts()[part] += 1;
                let parts = greatest.parts();
                let part = (0..3)
                    .map(|offset| (part + offset) % 3)
                    .find(|part| *parts[*part] > 0);
                if let Some(part) = part {
                    *parts[part] -= 1;
                }
            }
        }
        let bound = match index(tc, 5) {
            0 => Bound::AtLeast(least),
            1 => Bound::Exactly(least),
            2 => Bound::Exactly(greatest),
            _ => Bound::AtMost(greatest),
        };
        let mut bounds = [[Bound::Unlimited; LABELS]; 2];
        match outcome {
            Some(outcome) => bounds[outcome][label] = bound,
            None => bounds.iter_mut().for_each(|bounds| bounds[label] = bound),
        }
        Self {
            bounds,
            is_split: outcome.is_some(),
            spelling: index(tc, 6),
        }
    }

    /// Whether the contract allows an execution.
    #[must_use]
    pub fn allows(&self, execution: &Execution) -> bool {
        let bounds = self.bounds[usize::from(!execution.is_success)];
        let mut bounds = bounds.into_iter().enumerate();
        bounds.all(|(label, bound)| bound.allows(execution.count(label), execution.lengths))
    }

    /// Writes the grade as `#[effect]` does, so that another function can state the same one.
    fn grade(&self) -> String {
        let numbers = || self.bounds.iter().flatten().map(|bound| bound.number());
        let last = (0..2).rfind(|slice| numbers().any(|number| number.factors[*slice] > 0));
        let [success, failure] = self.bounds;
        let grade = (0..LABELS).rfold("()".to_owned(), |rest, label| {
            let last = last.unwrap_or(0);
            let [success, failure] = [success, failure].map(|bounds| bounds[label].to_type(last));
            let bound = if self.is_split {
                format!("efekt::grade::OnOutcome<{success}, {failure}>")
            } else {
                success
            };
            let label = ["Read", "Write"][label];
            format!("(efekt::grade::Occurs<{label}, {bound}>, {rest})")
        });
        match last {
            Some(_) => format!("efekt::grade::Depends<(&'a [u64], u8, &'a [u64]), {grade}>"),
            None => grade,
        }
    }

    fn render(&self, names: [&str; 2]) -> String {
        let bounds = |bounds: [Bound; LABELS]| {
            let [read, write] = bounds.map(|bound| bound.render(names, self.spelling));
            format!("Read = {read}, Write = {write}")
        };
        let [success, failure] = self.bounds.map(bounds);
        if self.is_split {
            format!("on_ok({success}), on_err({failure})")
        } else {
            success
        }
    }
}

/// A number as somebody could write it, and as somebody could perform that many operations.
#[derive(Clone, Debug)]
pub enum Expression {
    /// A literal.
    Literal(usize),
    /// The length of one of the slices.
    Length(usize),
    /// A sum.
    Sum(Box<Self>, Box<Self>),
    /// A multiple, with the factor on the left if this is true.
    Multiple(usize, Box<Self>, bool),
}

impl Expression {
    /// Generates an expression.
    #[must_use]
    pub fn draw(tc: &TestCase, depth: usize) -> Self {
        match index(tc, if depth == 0 { 3 } else { 7 }) {
            0 => Self::Literal(index(tc, 13)),
            1 | 2 => Self::Length(index(tc, 2)),
            3 | 4 => {
                let sides = [(); 2].map(|()| Box::new(Self::draw(tc, depth - 1)));
                let [left, right] = sides;
                Self::Sum(left, right)
            }
            _ => {
                let factor = [0, 1, 2, 3, 7, 10, 99, 1_000_000][index(tc, 8)];
                let number = Box::new(Self::draw(tc, depth - 1));
                Self::Multiple(factor, number, tc.draw_silent(gs::booleans()))
            }
        }
    }

    /// The number that this stands for.
    #[must_use]
    pub fn number(&self) -> Number {
        match self {
            Self::Literal(constant) => Number {
                constant: *constant,
                factors: [0; 2],
            },
            Self::Length(index) => {
                let mut number = Number::default();
                number.factors[*index] = 1;
                number
            }
            Self::Sum(left, right) => {
                let (left, right) = (left.number(), right.number());
                Number {
                    constant: left.constant + right.constant,
                    factors: [0, 1].map(|index| left.factors[index] + right.factors[index]),
                }
            }
            Self::Multiple(factor, number, _) => {
                let Number { constant, factors } = number.number();
                Number {
                    constant: constant * factor,
                    factors: factors.map(|other| other * factor),
                }
            }
        }
    }

    /// Writes statements that read exactly this number of times.
    #[must_use]
    pub fn operations(&self, names: [&str; 2]) -> String {
        match self {
            Self::Literal(count) => {
                format!("for _ in 0..{count} {{ let _ = env.store().read().await; }}\n")
            }
            Self::Length(index) => {
                let name = names[*index];
                format!("for _ in {name} {{ let _ = env.store().read().await; }}\n")
            }
            Self::Sum(left, right) => left.operations(names) + &right.operations(names),
            Self::Multiple(factor, number, _) => {
                format!("for _ in 0..{factor} {{\n{}}}\n", number.operations(names))
            }
        }
    }
}

/// Writes the expression with the names of [`NAMES`].
impl fmt::Display for Expression {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Literal(literal) => write!(formatter, "{literal}"),
            Self::Length(index) => write!(formatter, "{}.len()", NAMES[*index]),
            Self::Sum(left, right) => write!(formatter, "({left} + {right})"),
            Self::Multiple(factor, number, true) => write!(formatter, "{factor} * {number}"),
            Self::Multiple(factor, number, false) => write!(formatter, "{number} * {factor}"),
        }
    }
}

/// A function that reads as often as one expression says, with a contract that states another number.
#[derive(Clone, Debug)]
pub struct Statements {
    performed: Expression,
    bound: Bound,
    spelling: usize,
}

impl Statements {
    /// Generates a function whose contract differs at most a little from what it does.
    #[must_use]
    pub fn draw(tc: &TestCase) -> Self {
        let performed = Expression::draw(tc, 3);
        let mut number = performed.number();
        let part = index(tc, 3);
        match index(tc, 5) {
            0 | 1 => {}
            2 => *number.parts()[part] += 1,
            3 => number.factors.reverse(),
            _ => {
                let part = &mut *number.parts()[part];
                *part = part.saturating_sub(1);
            }
        }
        let bound = match index(tc, 4) {
            0 | 1 => Bound::Exactly(number),
            2 => Bound::AtMost(number),
            _ => Bound::AtLeast(number),
        };
        Self {
            performed,
            bound,
            spelling: index(tc, 6),
        }
    }

    /// Whether the function fulfills its contract for all lengths.
    #[must_use]
    pub fn is_allowed(&self) -> bool {
        let performed = self.performed.number();
        match self.bound {
            Bound::Exactly(number) => performed == number,
            Bound::AtMost(number) => performed.is_at_most(number),
            Bound::AtLeast(number) => number.is_at_most(performed),
            Bound::Unlimited => true,
        }
    }

    /// Writes two functions. The first one states the number as the expression, and the second one calls it.
    #[must_use]
    pub fn render(&self, name: &str) -> String {
        let [first, second, ..] = NAMES;
        let bound = self.bound.render([second, first], self.spelling);
        let mut source = String::new();
        let _ = write!(
            source,
            "#[effect] #[requires(Store)] #[effects(Read = exactly({}))]\n\
             pub async fn {name}_callee({first}: &[u64], {second}: &[u64]) -> Result<(), ()> {{\n\
             {}Ok(())\n}}\n\
             #[effect] #[requires(Store)] #[effects(Read = {bound})]\n\
             pub async fn {name}({first}: &[u64], {second}: &[u64]) -> Result<(), ()> {{\n\
             {name}_callee({second}, {first}).await\n}}\n",
            self.performed,
            self.performed.operations([first, second]),
        );
        source
    }
}
