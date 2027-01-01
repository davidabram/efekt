//! Programs whose effects depend on the lengths of two slices.
//!
//! [`Function::run`] says what a function does for certain lengths. It uses nothing of `efekt`, and knows
//! each slice only by its length. The names of the variables are drawn independently of what they mean.

use std::fmt::{self, Write as _};

use hegel::{TestCase, generators as gs};

/// The names that parameters and variables have.
const NAMES: [&str; 6] = ["items", "others", "rest", "r#type", "count", "is_done"];

/// How many of them slices can have. Lengths and answers can have any of the names.
const SLICES: usize = 4;

/// The greatest length that is tried for each slice.
pub const LENGTH: usize = 6;

/// The number of scripts that are tried for each pair of lengths.
pub const SCRIPTS: u64 = 40;

/// The number of effects.
pub const LABELS: usize = 2;

/// The methods that perform them.
const METHODS: [&str; LABELS] = ["read", "write"];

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
    /// The same, in parentheses.
    Parenthesized(usize),
    /// All of its elements.
    Whole(usize),
    /// Everything but the first element, if there is one.
    Tail(usize),
    /// Everything but this number of elements. Without them, the function panics.
    From(usize, usize),
    /// This number of elements. Without them, the function panics.
    Until(usize, usize),
    /// One of two others.
    Either(usize, usize),
}

impl Value {
    /// Writes what follows the name of the variable.
    fn render(self) -> String {
        match self {
            Self::Name(slice) => format!(" = {}", NAMES[slice]),
            Self::Typed(slice) => format!(": &[_] = {}", NAMES[slice]),
            Self::Parenthesized(slice) => format!(" = ({})", NAMES[slice]),
            Self::Whole(slice) => format!(" = &({})[..]", NAMES[slice]),
            Self::Tail(slice) => format!(" = &{0}[{0}.len().min(1)..]", NAMES[slice]),
            Self::From(slice, count) => format!(" = &{}[{count}..]", NAMES[slice]),
            Self::Until(slice, count) => format!(" = &{}[..{count}]", NAMES[slice]),
            Self::Either(first, second) => {
                let (first, second) = (NAMES[first], NAMES[second]);
                format!(" = if env.store().decide() {{ {first} }} else {{ {second} }}")
            }
        }
    }
}

/// What a condition asks about the length of a slice.
#[derive(Clone, Copy, Debug)]
pub enum Question {
    /// `items.is_empty()`, or the opposite.
    Empty(bool),
    /// A comparison with a number, which is on the left if this is true.
    Compared(Operator, usize, bool),
}

/// An operator that compares two numbers.
#[derive(Clone, Copy, Debug)]
pub enum Operator {
    /// `==`
    Equal,
    /// `!=`
    Different,
    /// `<`
    Less,
    /// `<=`
    AtMost,
    /// `>`
    Greater,
    /// `>=`
    AtLeast,
}

impl Question {
    fn draw(tc: &TestCase) -> Self {
        if index(tc, 3) == 0 {
            return Self::Empty(tc.draw_silent(gs::booleans()));
        }
        let operators = [
            Operator::Equal,
            Operator::Different,
            Operator::Less,
            Operator::AtMost,
            Operator::Greater,
            Operator::AtLeast,
        ];
        let operator = operators[index(tc, operators.len())];
        let number = index(tc, LENGTH);
        Self::Compared(operator, number, tc.draw_silent(gs::booleans()))
    }

    fn is_true(self, length: usize) -> bool {
        match self {
            Self::Empty(is_expected) => (length == 0) == is_expected,
            Self::Compared(operator, number, is_reversed) => {
                let (left, right) = if is_reversed {
                    (number, length)
                } else {
                    (length, number)
                };
                match operator {
                    Operator::Equal => left == right,
                    Operator::Different => left != right,
                    Operator::Less => left < right,
                    Operator::AtMost => left <= right,
                    Operator::Greater => left > right,
                    Operator::AtLeast => left >= right,
                }
            }
        }
    }

    /// Writes the question for a slice.
    fn render(self, slice: &str) -> String {
        match self {
            Self::Empty(true) => format!("{slice}.is_empty()"),
            Self::Empty(false) => format!("!{slice}.is_empty()"),
            Self::Compared(..) => self.compare(&format!("{slice}.len()")),
        }
    }

    /// Writes the question for a length.
    fn compare(self, length: &str) -> String {
        match self {
            Self::Empty(true) => format!("{length} == 0"),
            Self::Empty(false) => format!("{length} != 0"),
            Self::Compared(operator, number, is_reversed) => {
                let operator = match operator {
                    Operator::Equal => "==",
                    Operator::Different => "!=",
                    Operator::Less => "<",
                    Operator::AtMost => "<=",
                    Operator::Greater => ">",
                    Operator::AtLeast => ">=",
                };
                if is_reversed {
                    format!("{number} {operator} {length}")
                } else {
                    format!("{length} {operator} {number}")
                }
            }
        }
    }
}

/// What decides whether a branch runs.
#[derive(Clone, Debug)]
pub enum Condition {
    /// Asks for the length of a slice.
    Ask(Question, usize),
    /// Asks for a length that a variable contains.
    Compare(Question, usize),
    /// Uses an answer that a variable contains. It is in parentheses if this is true.
    Stored(usize, bool),
    /// Performs the effect with this index, and asks whether it succeeds.
    Operate(usize),
    /// Asks the script.
    Decide,
    /// `!condition`
    Not(Box<Self>),
    /// `left && right`
    And(Box<Self>, Box<Self>),
    /// `left || right`
    Or(Box<Self>, Box<Self>),
}

impl Condition {
    fn render(&self) -> String {
        match self {
            Self::Ask(question, slice) => question.render(NAMES[*slice]),
            Self::Compare(question, length) => question.compare(NAMES[*length]),
            Self::Stored(name, false) => NAMES[*name].to_owned(),
            Self::Stored(name, true) => format!("({})", NAMES[*name]),
            Self::Operate(label) => format!("env.store().{}().await.is_ok()", METHODS[*label]),
            Self::Decide => "env.store().decide()".to_owned(),
            Self::Not(condition) => format!("!({})", condition.render()),
            Self::And(left, right) => format!("({} && {})", left.render(), right.render()),
            Self::Or(left, right) => format!("({} || {})", left.render(), right.render()),
        }
    }
}

/// How a function takes one element off a slice, and names the others.
#[derive(Clone, Copy, Debug)]
pub enum Split {
    /// `if let Some((0, rest)) = items.split_first()`, which matches every element, since all of them are 0. But
    /// the compiler does not know that.
    Zero,
    /// The same with a 1, which matches none of them.
    One,
    /// `if let Some((_, rest)) = items.split_first()`
    First,
    /// `match items.split_last()`, where the first arm is for an empty slice.
    Last,
    /// `match items.split_first()`, where the last arm is for everything else.
    Other,
}

impl Split {
    fn render(self, [slice, name]: [&str; 2], [then, otherwise]: [String; 2]) -> String {
        match self {
            Self::Zero => format!(
                "if let Some((0, {name})) = {slice}.split_first() {then} else {otherwise}\n"
            ),
            Self::One => format!(
                "if let Some((1, {name})) = {slice}.split_first() {then} else {otherwise}\n"
            ),
            Self::First => format!(
                "if let Some((_, {name})) = {slice}.split_first() {then} else {otherwise}\n"
            ),
            Self::Last => format!(
                "match {slice}.split_last() {{\nNone => {otherwise}\nSome((_, {name})) => {then}\n}}\n"
            ),
            Self::Other => format!(
                "match {slice}.split_first() {{\nSome((_, {name})) => {then}\n_ => {otherwise}\n}}\n"
            ),
        }
    }
}

/// What is between the elements that a pattern names one by one.
#[derive(Clone, Copy, Debug)]
pub enum Rest {
    /// Nothing, so the pattern is for a single length.
    Nothing,
    /// `..`
    Anything,
    /// `rest @ ..`
    Named(usize),
}

/// What a pattern matches.
#[derive(Clone, Debug)]
pub enum Pattern {
    /// `[_, rest @ .., _]` for a slice.
    Elements {
        /// The elements before and after the others.
        sides: [usize; 2],
        /// The other elements.
        rest: Rest,
        /// Whether the first element has to be 0, as all of them are, or 1. The compiler does not know which one
        /// matches.
        first: Option<bool>,
    },
    /// `0 | 2..=4` for a length. Without a last one, all greater lengths match as well.
    Lengths(Vec<(usize, Option<usize>)>),
    /// A new name for the slice or the length.
    Name(usize),
}

impl Pattern {
    /// The variables of the pattern and their values, if it matches.
    fn matched(&self, length: usize) -> Option<Vec<(usize, usize)>> {
        match self {
            Self::Elements { sides, rest, first } => {
                let others = length.checked_sub(sides[0] + sides[1])?;
                let is_matched = match rest {
                    Rest::Nothing => others == 0,
                    Rest::Anything | Rest::Named(_) => true,
                };
                let variable = match rest {
                    Rest::Named(name) => vec![(*name, others)],
                    Rest::Nothing | Rest::Anything => Vec::new(),
                };
                (is_matched && *first != Some(false)).then_some(variable)
            }
            Self::Lengths(ranges) => {
                let mut ranges = ranges.iter();
                let is_matched = ranges.any(|(least, greatest)| match greatest {
                    Some(greatest) => (*least..=*greatest).contains(&length),
                    None => length >= *least,
                });
                is_matched.then(Vec::new)
            }
            Self::Name(name) => Some(vec![(*name, length)]),
        }
    }

    fn render(&self) -> String {
        match self {
            Self::Elements { sides, rest, first } => {
                let mut elements = vec!["_".to_owned(); sides[0]];
                elements.extend(match rest {
                    Rest::Nothing => None,
                    Rest::Anything => Some("..".to_owned()),
                    Rest::Named(name) => Some(format!("{} @ ..", NAMES[*name])),
                });
                elements.extend(vec!["_".to_owned(); sides[1]]);
                if let Some(is_matched) = first {
                    elements[0] = u8::from(!is_matched).to_string();
                }
                format!("[{}]", elements.join(", "))
            }
            Self::Lengths(ranges) => {
                let ranges = ranges.iter().map(|(least, greatest)| match greatest {
                    Some(greatest) if least == greatest => least.to_string(),
                    Some(greatest) if least % 2 == 0 => format!("{least}..={greatest}"),
                    Some(greatest) => format!("{least}..{}", greatest + 1),
                    None => format!("{least}.."),
                });
                ranges.collect::<Vec<_>>().join(" | ")
            }
            Self::Name(name) => NAMES[*name].to_owned(),
        }
    }
}

/// What a `match` is about.
#[derive(Clone, Copy, Debug)]
pub enum Subject {
    /// A slice.
    Slice(usize),
    /// The length of a slice.
    Length(usize),
    /// A variable that contains a length.
    Number(usize),
}

/// An arm of a `match`.
#[derive(Clone, Debug)]
pub struct Arm {
    pattern: Pattern,
    guard: Option<Condition>,
    body: Vec<Statement>,
}

/// A method that turns an iterator into another one.
#[derive(Clone, Copy, Debug)]
pub enum Adapter {
    /// `take(2)`
    Take(usize),
    /// `skip(2)`
    Skip(usize),
    /// `enumerate()`
    Enumerate,
    /// `rev()`
    Rev,
    /// `filter(|_| true)`, or `false`. The compiler does not know what the closure returns.
    Filter(bool),
}

impl Adapter {
    /// Does the same with a list.
    fn adapt(self, elements: &mut Vec<usize>) {
        match self {
            Self::Take(count) => elements.truncate(count),
            Self::Skip(count) => {
                elements.drain(..count.min(elements.len()));
            }
            Self::Enumerate => {}
            Self::Rev => elements.reverse(),
            Self::Filter(is_kept) => elements.retain(|_| is_kept),
        }
    }

    fn render(self) -> String {
        match self {
            Self::Take(count) => format!(".take({count})"),
            Self::Skip(count) => format!(".skip({count})"),
            Self::Enumerate => ".enumerate()".to_owned(),
            Self::Rev => ".rev()".to_owned(),
            Self::Filter(is_kept) => format!(".filter(|_| {is_kept})"),
        }
    }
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

/// A part of a function that stores what is known about a length, or uses it.
#[derive(Clone, Debug)]
pub enum Followed {
    /// Visits what is left of a slice, or of `0..count` if this is true.
    Adapted(bool, usize, Vec<Adapter>, Vec<Statement>),
    /// `let count = items.len();`
    Measure(usize, usize),
    /// `let is_done = items.is_empty();`
    Store(usize, Condition),
    /// Gives a length or an answer another name. The old one is in parentheses if this is true.
    Alias(usize, usize, bool),
    /// `match`, where the last statements are for everything that no arm matches.
    Select(Subject, Vec<Arm>, Vec<Statement>),
    /// `if is_done && let [_, rest @ ..] = items`
    Destructure(Option<Condition>, usize, Pattern, [Vec<Statement>; 2]),
    /// Takes a slice apart, or returns.
    DestructureOrReturn(usize, Pattern, bool),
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
    /// Stores what is known about a length, or uses it.
    Follow(Followed),
    /// Does something a fixed number of times.
    Repeat(usize, Vec<Statement>),
    /// Asks the script.
    Choose(Vec<Statement>, Vec<Statement>),
    /// Distinguishes two cases.
    Test(Condition, Vec<Statement>, Vec<Statement>),
    /// Takes an element off a slice, where the other ones get a name for the first statements. The last ones are
    /// for an empty slice.
    Split(Split, usize, usize, Vec<Statement>, Vec<Statement>),
    /// Takes an element off a slice, or returns. The other ones get a name.
    SplitOrReturn(usize, usize, bool),
    /// Uses the element at a position. Without it, the function panics.
    Index(usize, usize),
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

/// How a function ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ending {
    /// It returns `Ok`.
    Success,
    /// It returns `Err`.
    Failure,
    /// It panics.
    Panic,
}

/// What a function does for certain lengths.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Execution {
    /// The lengths of both arguments.
    pub lengths: [usize; 2],
    /// How the function ends.
    pub ending: Ending,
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
    match index(tc, if is_certain { 7 } else { 8 }) {
        0..2 => Visit::Elements,
        2 | 3 => Visit::Iterator,
        4 | 5 => Visit::Indices,
        6 => Visit::Skipping,
        _ => Visit::Others,
    }
}

/// What a variable contains.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Slice,
    Number,
    Answer,
}

/// What is possible at some place in a function.
#[derive(Clone)]
struct Place {
    /// The names of slices. A name can occur several times, which makes it more likely.
    names: Vec<usize>,
    /// The names of variables that contain a length.
    numbers: Vec<usize>,
    /// The names of variables that contain an answer.
    answers: Vec<usize>,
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

    fn introduce(&mut self, kind: Kind, name: usize) {
        let kinds = [Kind::Slice, Kind::Number, Kind::Answer];
        let names = [&mut self.names, &mut self.numbers, &mut self.answers];
        for (other, names) in kinds.into_iter().zip(names) {
            if kind == other {
                names.push(name);
            } else {
                names.retain(|other| *other != name);
            }
        }
    }

    /// Draws any name for something other than a slice, unless it hides the last slice.
    fn other_name(&self, tc: &TestCase) -> usize {
        let name = index(tc, NAMES.len());
        let is_possible = self.names.iter().any(|other| *other != name);
        if is_possible { name } else { SLICES }
    }

    fn statements(&self, tc: &TestCase, is_loop: bool) -> Vec<Statement> {
        let mut place = self.clone();
        place.depth += 1;
        place.loops += usize::from(is_loop);
        let count = 1 + index(tc, if self.depth > 2 { 2 } else { 3 });
        (0..count).map(|_| place.statement(tc)).collect()
    }

    fn statement(&mut self, tc: &TestCase) -> Statement {
        match index(tc, 6) {
            0 => return self.informed(tc),
            1 => return Statement::Follow(self.followed(tc)),
            _ => {}
        }
        let choices = if self.depth > 3 { 7 } else { 16 };
        self.choose(tc, index(tc, choices))
    }

    /// Generates a statement that says something about the length of a slice, or depends on it.
    fn informed(&mut self, tc: &TestCase) -> Statement {
        let slice = self.name(tc);
        let name = index(tc, SLICES);
        match index(tc, if self.depth > 3 { 5 } else { 8 }) {
            0 => {
                self.introduce(Kind::Slice, name);
                Statement::Bind(name, Value::From(slice, index(tc, 3)))
            }
            1 => {
                self.introduce(Kind::Slice, name);
                Statement::Bind(name, Value::Until(slice, index(tc, 3)))
            }
            2 => {
                self.introduce(Kind::Slice, name);
                Statement::SplitOrReturn(slice, name, tc.draw_silent(gs::booleans()))
            }
            3 => Statement::Index(slice, index(tc, 3)),
            4 => {
                let is_success = tc.draw_silent(gs::booleans());
                let exit = vec![Statement::Return(is_success)];
                Statement::Test(self.condition(tc, 2), exit, Vec::new())
            }
            5 => {
                let (then, otherwise) = (self.statements(tc, false), self.statements(tc, false));
                Statement::Test(self.condition(tc, 2), then, otherwise)
            }
            6 => {
                let mut place = self.clone();
                place.introduce(Kind::Slice, name);
                let then = place.statements(tc, false);
                let splits = [
                    Split::First,
                    Split::Last,
                    Split::Other,
                    Split::Zero,
                    Split::One,
                ];
                let split = splits[index(tc, splits.len())];
                Statement::Split(split, slice, name, then, self.statements(tc, false))
            }
            _ => {
                let exit = match index(tc, 3) {
                    0 => Statement::Return(true),
                    _ => Statement::Break(0),
                };
                let operation = Statement::Operate(index(tc, LABELS), handling(tc));
                Statement::Each(visit(tc, true), slice, vec![operation, exit])
            }
        }
    }

    /// Generates a statement that stores a length or an answer, or a pattern or an iterator that depends on one.
    fn followed(&mut self, tc: &TestCase) -> Followed {
        let slice = self.name(tc);
        match index(tc, if self.depth > 3 { 6 } else { 12 }) {
            0 => {
                let name = self.other_name(tc);
                self.introduce(Kind::Number, name);
                Followed::Measure(name, slice)
            }
            1 | 2 => {
                let condition = self.condition(tc, 1);
                let name = self.other_name(tc);
                self.introduce(Kind::Answer, name);
                Followed::Store(name, condition)
            }
            3 => {
                let count = self.numbers.len() + self.answers.len();
                if count == 0 {
                    return self.followed(tc);
                }
                let position = index(tc, count);
                let (kind, other) = match self.numbers.get(position) {
                    Some(number) => (Kind::Number, *number),
                    None => (Kind::Answer, self.answers[position - self.numbers.len()]),
                };
                let name = self.other_name(tc);
                self.introduce(kind, name);
                Followed::Alias(name, other, tc.draw_silent(gs::booleans()))
            }
            4 => {
                let pattern = self.elements(tc);
                Followed::DestructureOrReturn(slice, pattern, tc.draw_silent(gs::booleans()))
            }
            5 => {
                let body = vec![Statement::Operate(index(tc, LABELS), handling(tc))];
                self.adapted(tc, body)
            }
            6 | 7 => {
                let body = self.statements(tc, true);
                self.adapted(tc, body)
            }
            8 | 9 => {
                let first = (index(tc, 3) == 0).then(|| self.condition(tc, 1));
                let mut place = self.clone();
                let pattern = place.elements(tc);
                let branches = [place.statements(tc, false), self.statements(tc, false)];
                Followed::Destructure(first, slice, pattern, branches)
            }
            _ => self.select(tc, |place, tc| place.statements(tc, false)),
        }
    }

    /// Generates a loop that visits only some of the elements.
    fn adapted(&self, tc: &TestCase, body: Vec<Statement>) -> Followed {
        let is_number = !self.numbers.is_empty() && index(tc, 3) == 0;
        let name = if is_number {
            self.numbers[index(tc, self.numbers.len())]
        } else {
            self.name(tc)
        };
        let count = usize::from(!is_number) + index(tc, 3);
        let mut is_filtered = false;
        let adapters = (0..count).map(|_| match index(tc, 10) {
            0..4 => Adapter::Take(index(tc, LENGTH)),
            4..7 => Adapter::Skip(index(tc, 4)),
            7 if self.can_call => {
                is_filtered = true;
                Adapter::Filter(tc.draw_silent(gs::booleans()))
            }
            8 if !is_filtered => Adapter::Rev,
            _ => Adapter::Enumerate,
        });
        let adapters = adapters.collect();
        Followed::Adapted(is_number, name, adapters, body)
    }

    /// Generates a pattern for a slice, and introduces its variable.
    fn elements(&mut self, tc: &TestCase) -> Pattern {
        let sides = [index(tc, 3), index(tc, 4).saturating_sub(2)];
        let rest = match index(tc, 4) {
            0 => Rest::Nothing,
            1 => Rest::Anything,
            _ => {
                let name = index(tc, SLICES);
                self.introduce(Kind::Slice, name);
                Rest::Named(name)
            }
        };
        let is_first = sides[0] > 0 && index(tc, 3) == 0;
        let first = is_first.then(|| tc.draw_silent(gs::booleans()));
        Pattern::Elements { sides, rest, first }
    }

    /// Generates a `match`.
    ///
    /// A guard can run once for each alternative that matches. So it only asks the script if there is one.
    fn select(&self, tc: &TestCase, body: impl Fn(&Self, &TestCase) -> Vec<Statement>) -> Followed {
        let subject = match index(tc, 4) {
            0 if !self.numbers.is_empty() => {
                Subject::Number(self.numbers[index(tc, self.numbers.len())])
            }
            0 | 1 => Subject::Length(self.name(tc)),
            _ => Subject::Slice(self.name(tc)),
        };
        let count = 1 + index(tc, 3);
        let arms = (0..count).map(|_| {
            let mut place = self.clone();
            let pattern = match (index(tc, 6), subject) {
                (0, Subject::Slice(_)) => {
                    let name = index(tc, SLICES);
                    place.introduce(Kind::Slice, name);
                    Pattern::Name(name)
                }
                (0, _) => {
                    let name = place.other_name(tc);
                    place.introduce(Kind::Number, name);
                    Pattern::Name(name)
                }
                (_, Subject::Slice(_)) => place.elements(tc),
                _ => {
                    let ranges = (0..=index(tc, 2)).map(|_| {
                        let least = index(tc, LENGTH);
                        let greatest = index(tc, 4).checked_sub(1);
                        (least, greatest.map(|others| least + others))
                    });
                    Pattern::Lengths(ranges.collect())
                }
            };
            let is_single = !matches!(&pattern, Pattern::Lengths(ranges) if ranges.len() > 1);
            let guard = tc.draw_silent(gs::booleans()).then(|| match index(tc, 3) {
                0 if is_single => Condition::Decide,
                _ => place.question(tc),
            });
            let body = body(&place, tc);
            Arm {
                pattern,
                guard,
                body,
            }
        });
        let arms = arms.collect();
        Followed::Select(subject, arms, body(self, tc))
    }

    /// Generates a condition that depends on a length, or that is already known.
    fn question(&self, tc: &TestCase) -> Condition {
        match index(tc, 4) {
            0 if !self.numbers.is_empty() => {
                let number = self.numbers[index(tc, self.numbers.len())];
                Condition::Compare(Question::draw(tc), number)
            }
            1 | 2 if !self.answers.is_empty() => {
                let answer = self.answers[index(tc, self.answers.len())];
                Condition::Stored(answer, tc.draw_silent(gs::booleans()))
            }
            _ => Condition::Ask(Question::draw(tc), self.name(tc)),
        }
    }

    fn condition(&self, tc: &TestCase, depth: usize) -> Condition {
        let part = || Box::new(self.condition(tc, depth - 1));
        match index(tc, if depth == 0 { 6 } else { 10 }) {
            0..4 => self.question(tc),
            4 => Condition::Operate(index(tc, LABELS)),
            5 => Condition::Decide,
            6 => Condition::Not(part()),
            7 | 8 => Condition::And(part(), part()),
            _ => Condition::Or(part(), part()),
        }
    }

    /// Generates a function that asks for so many lengths of both slices that the compiler does not look at every
    /// case. Each answer decides about an effect.
    ///
    /// The function also visits both slices. Otherwise, its contract would hardly ever depend on both lengths, and
    /// the compiler would not need any cases.
    fn crowded(&mut self, tc: &TestCase) -> Vec<Statement> {
        let count = 5 + index(tc, 4);
        let label = index(tc, LABELS);
        let operation = || vec![Statement::Operate(label, Handling::Ignore)];
        let visits = self.names.iter();
        let visits: Vec<_> = visits
            .map(|slice| Statement::Each(Visit::Elements, *slice, operation()))
            .collect();
        let statements = (0..count).map(|_| {
            let question = Condition::Ask(Question::draw(tc), self.name(tc));
            let condition = match index(tc, 4) {
                0 => Condition::And(Box::new(question), Box::new(self.condition(tc, 0))),
                1 => Condition::Or(Box::new(question), Box::new(self.condition(tc, 0))),
                _ => question,
            };
            let (then, otherwise) = match index(tc, 3) {
                0 => (Vec::new(), operation()),
                1 => (operation(), operation()),
                _ => (operation(), Vec::new()),
            };
            Statement::Test(condition, then, otherwise)
        });
        statements.chain(visits).collect()
    }

    /// Generates a function that finds out something about the lengths, and then uses what it knows.
    fn refined(&mut self, tc: &TestCase) -> Vec<Statement> {
        let count = 1 + index(tc, 3);
        let mut statements: Vec<_> = (0..count).map(|_| self.informed(tc)).collect();
        if index(tc, 3) > 0 {
            statements.push(Statement::Operate(index(tc, LABELS), handling(tc)));
        }
        let latest = self.names[self.names.len() - 1];
        statements.push(if self.can_call && tc.draw_silent(gs::booleans()) {
            Statement::Call(Way::Direct, [latest, self.name(tc)], handling(tc))
        } else {
            let body = vec![Statement::Operate(index(tc, LABELS), handling(tc))];
            Statement::Each(visit(tc, true), latest, body)
        });
        statements
    }

    /// Generates a function that stores what it finds out about the lengths, and then uses it.
    ///
    /// Whether the compiler takes an arm of a `match` for impossible is only visible if the arms do something
    /// that a contract with a length tells apart, and nothing else decides about that.
    fn remembered(&mut self, tc: &TestCase) -> Vec<Statement> {
        let count = index(tc, 4);
        let mut statements: Vec<_> = (0..count)
            .map(|_| Statement::Follow(self.followed(tc)))
            .collect();
        let label = index(tc, LABELS);
        let operation = || vec![Statement::Operate(label, handling(tc))];
        let arm = |place: &Self, tc: &TestCase| match index(tc, 4) {
            0 => Vec::new(),
            1 => operation(),
            _ => vec![Statement::Each(
                visit(tc, true),
                place.name(tc),
                operation(),
            )],
        };
        statements.push(match index(tc, 6) {
            0 => Statement::Follow(self.adapted(tc, operation())),
            1 => Statement::Test(self.question(tc), operation(), Vec::new()),
            2 if self.can_call => {
                let latest = self.names[self.names.len() - 1];
                Statement::Call(Way::Direct, [latest, self.name(tc)], handling(tc))
            }
            2 | 3 => Statement::Each(visit(tc, true), self.name(tc), operation()),
            _ => Statement::Follow(self.select(tc, arm)),
        });
        statements
    }

    /// Generates statements that read once for each element of a slice, whichever way they take.
    ///
    /// Sometimes, one of the ways is wrong. Since nothing else is, this is visible if the compiler confuses two ways.
    fn visit(&self, tc: &TestCase, slice: usize, depth: usize) -> Vec<Statement> {
        let mut place = self.clone();
        let name = Some(place.other_name(tc)).filter(|name| *name != slice);
        let name = name.unwrap_or(SLICES);
        match index(tc, if depth == 0 { 1 } else { 7 }) {
            0 => Self::visit_directly(tc, slice, name),
            1 => {
                let branches = [(); 2].map(|()| self.visit(tc, slice, depth - 1));
                let [then, otherwise] = branches;
                vec![Statement::Test(self.pure(tc), then, otherwise)]
            }
            2 => {
                let condition = self.pure(tc);
                place.introduce(Kind::Answer, name);
                let branches = [(); 2].map(|()| place.visit(tc, slice, depth - 1));
                let [then, otherwise] = branches;
                let answer = Condition::Stored(name, tc.draw_silent(gs::booleans()));
                let is_reversed = tc.draw_silent(gs::booleans());
                let condition_of_branch = if is_reversed {
                    Condition::Not(Box::new(answer))
                } else {
                    answer
                };
                vec![
                    Statement::Follow(Followed::Store(name, condition)),
                    Statement::Test(condition_of_branch, then, otherwise),
                ]
            }
            3 => {
                let first = (index(tc, 3) == 0).then(|| self.pure(tc));
                let pattern = place.elements(tc);
                let then = place.visit_matched(tc, slice, &pattern, depth - 1);
                let branches = [then, self.visit(tc, slice, depth - 1)];
                let item = Followed::Destructure(first, slice, pattern, branches);
                vec![Statement::Follow(item)]
            }
            4 => {
                let arms = (0..=index(tc, 2)).map(|_| {
                    let least = index(tc, LENGTH);
                    let greatest = index(tc, 4).checked_sub(1).map(|others| least + others);
                    Arm {
                        pattern: Pattern::Lengths(vec![(least, greatest)]),
                        guard: (index(tc, 3) == 0).then(|| self.pure(tc)),
                        body: self.visit(tc, slice, depth - 1),
                    }
                });
                let arms = arms.collect();
                let otherwise = self.visit(tc, slice, depth - 1);
                let item = Followed::Select(Subject::Length(slice), arms, otherwise);
                vec![Statement::Follow(item)]
            }
            _ => {
                let arms = (0..=index(tc, 2)).map(|_| {
                    let mut place = self.clone();
                    let pattern = place.elements(tc);
                    Arm {
                        guard: (index(tc, 3) == 0).then(|| place.pure(tc)),
                        body: place.visit_matched(tc, slice, &pattern, depth - 1),
                        pattern,
                    }
                });
                let arms = arms.collect();
                let otherwise = self.visit(tc, slice, depth - 1);
                let item = Followed::Select(Subject::Slice(slice), arms, otherwise);
                vec![Statement::Follow(item)]
            }
        }
    }

    /// Visits what a pattern has matched: each of its elements, and the others by their new name.
    fn visit_matched(
        &self,
        tc: &TestCase,
        slice: usize,
        pattern: &Pattern,
        depth: usize,
    ) -> Vec<Statement> {
        let Pattern::Elements {
            sides,
            rest: Rest::Named(name),
            ..
        } = pattern
        else {
            return self.visit(tc, slice, depth);
        };
        let count = sides[0] + sides[1];
        let mut statements = vec![Statement::Operate(0, Handling::Ignore); count];
        statements.extend(self.visit(tc, *name, depth));
        statements
    }

    /// Visits a slice with one or two loops. `name` is free for a variable.
    fn visit_directly(tc: &TestCase, slice: usize, name: usize) -> Vec<Statement> {
        let body = || vec![Statement::Operate(0, Handling::Ignore)];
        let adapted =
            |adapters| Statement::Follow(Followed::Adapted(false, slice, adapters, body()));
        let count = index(tc, LENGTH);
        match index(tc, 12) {
            0..3 => vec![Statement::Each(Visit::Elements, slice, body())],
            3 => vec![Statement::Each(Visit::Indices, slice, body())],
            4 => vec![adapted(vec![Adapter::Enumerate, Adapter::Rev])],
            5 => vec![
                Statement::Follow(Followed::Measure(name, slice)),
                Statement::Follow(Followed::Adapted(true, name, Vec::new(), body())),
            ],
            6..9 => vec![
                adapted(vec![Adapter::Take(count)]),
                adapted(vec![Adapter::Skip(count)]),
            ],
            9 => vec![
                adapted(vec![Adapter::Take(count + 2), Adapter::Skip(count)]),
                adapted(vec![Adapter::Take(count)]),
                adapted(vec![Adapter::Skip(count), Adapter::Skip(2)]),
            ],
            _ => match index(tc, 5) {
                0 => Vec::new(),
                1 => vec![adapted(Vec::new()), Statement::Operate(0, Handling::Ignore)],
                2 => vec![adapted(vec![Adapter::Filter(
                    tc.draw_silent(gs::booleans()),
                )])],
                3 => vec![adapted(vec![Adapter::Skip(1)])],
                _ => vec![adapted(vec![Adapter::Take(count)])],
            },
        }
    }

    /// Generates a condition without effects.
    fn pure(&self, tc: &TestCase) -> Condition {
        match index(tc, 5) {
            0 => Condition::Decide,
            1 => Condition::And(Box::new(self.question(tc)), Box::new(self.question(tc))),
            2 => Condition::Or(Box::new(self.question(tc)), Box::new(Condition::Decide)),
            _ => self.question(tc),
        }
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
                let name = index(tc, SLICES);
                self.introduce(Kind::Slice, name);
                Statement::Reassign(name, first, second)
            }
            3 | 4 if self.can_call && index(tc, 4) == 0 => {
                let (first, second) = (self.name(tc), self.name(tc));
                if first != second && tc.draw_silent(gs::booleans()) {
                    return Statement::Exchange(first, second);
                }
                let is_present = tc.draw_silent(gs::booleans());
                let name = if is_present {
                    index(tc, SLICES)
                } else {
                    second
                };
                self.introduce(Kind::Slice, name);
                Statement::Conditional(is_present, name, first)
            }
            3 | 4 => {
                let value = match index(tc, if self.can_call { 6 } else { 4 }) {
                    0 => Value::Name(self.name(tc)),
                    1 => Value::Parenthesized(self.name(tc)),
                    2 => Value::Whole(self.name(tc)),
                    3 => Value::Typed(self.name(tc)),
                    4 => Value::Tail(self.name(tc)),
                    _ => Value::Either(self.name(tc), self.name(tc)),
                };
                let name = index(tc, SLICES);
                self.introduce(Kind::Slice, name);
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
                Statement::Test(self.condition(tc, 1), then, otherwise)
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
    Panic,
}

/// The latest value of a variable. Answers are 0 or 1.
fn value(variables: &[(usize, usize)], name: usize) -> usize {
    let variable = variables.iter().rfind(|(other, _)| *other == name);
    variable
        .expect("the generator only uses variables that exist")
        .1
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

    fn call(&mut self, function: &Function, lengths: [usize; 2]) -> Ending {
        let mut variables: Vec<_> = function.parameters.into_iter().zip(lengths).collect();
        match self.statements(&function.statements, &mut variables) {
            Flow::Next | Flow::Return(true) => Ending::Success,
            Flow::Return(false) => Ending::Failure,
            Flow::Panic => Ending::Panic,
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

    fn is_true(&mut self, condition: &Condition, length: &impl Fn(usize) -> usize) -> bool {
        match condition {
            Condition::Ask(question, name) | Condition::Compare(question, name) => {
                question.is_true(length(*name))
            }
            Condition::Stored(name, _) => length(*name) == 1,
            Condition::Operate(label) => self.operate(*label),
            Condition::Decide => self.decide(),
            Condition::Not(condition) => !self.is_true(condition, length),
            Condition::And(left, right) => {
                self.is_true(left, length) && self.is_true(right, length)
            }
            Condition::Or(left, right) => self.is_true(left, length) || self.is_true(right, length),
        }
    }

    fn followed(&mut self, item: &Followed, variables: &mut Vec<(usize, usize)>) -> Flow {
        let known = variables.clone();
        let length = |name: usize| value(&known, name);
        match item {
            Followed::Adapted(_, name, adapters, body) => {
                let mut elements = (0..length(*name)).collect();
                for adapter in adapters {
                    adapter.adapt(&mut elements);
                }
                self.repeat(elements.len(), body, variables)
            }
            Followed::Measure(name, other) | Followed::Alias(name, other, _) => {
                variables.push((*name, length(*other)));
                Flow::Next
            }
            Followed::Store(name, condition) => {
                let is_true = self.is_true(condition, &length);
                variables.push((*name, usize::from(is_true)));
                Flow::Next
            }
            Followed::Select(subject, arms, otherwise) => {
                let (Subject::Slice(name) | Subject::Length(name) | Subject::Number(name)) =
                    subject;
                self.select(length(*name), arms, otherwise, variables)
            }
            Followed::Destructure(first, slice, pattern, [then, otherwise]) => {
                let is_possible = first
                    .as_ref()
                    .is_none_or(|first| self.is_true(first, &length));
                let matched = pattern.matched(length(*slice)).filter(|_| is_possible);
                let Some(variable) = matched else {
                    return self.statements(otherwise, variables);
                };
                let depth = variables.len();
                variables.extend(variable);
                let flow = self.statements(then, variables);
                variables.truncate(depth);
                flow
            }
            Followed::DestructureOrReturn(slice, pattern, is_success) => {
                let Some(variable) = pattern.matched(length(*slice)) else {
                    return Flow::Return(*is_success);
                };
                variables.extend(variable);
                Flow::Next
            }
        }
    }

    /// Tries the arms one after the other.
    fn select(
        &mut self,
        length: usize,
        arms: &[Arm],
        otherwise: &[Statement],
        variables: &mut Vec<(usize, usize)>,
    ) -> Flow {
        let depth = variables.len();
        for arm in arms {
            let Some(variable) = arm.pattern.matched(length) else {
                continue;
            };
            variables.extend(variable);
            let is_chosen = arm
                .guard
                .as_ref()
                .is_none_or(|guard| self.is_true(guard, &|name| value(variables, name)));
            if is_chosen {
                let flow = self.statements(&arm.body, variables);
                variables.truncate(depth);
                return flow;
            }
            variables.truncate(depth);
        }
        self.statements(otherwise, variables)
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
                end @ (Flow::Return(_) | Flow::Panic) => return end,
            }
        }
        Flow::Next
    }

    fn statement(&mut self, statement: &Statement, variables: &mut Vec<(usize, usize)>) -> Flow {
        let known = variables.clone();
        let length = |name: usize| value(&known, name);
        let after = |is_success: bool, handling: &Handling| match handling {
            Handling::Propagate if !is_success => Flow::Return(false),
            Handling::Propagate | Handling::Ignore => Flow::Next,
        };
        match statement {
            Statement::Operate(label, handling) => after(self.operate(*label), handling),
            Statement::Call(way, arguments, handling) => {
                let callee = self.callee.expect("the generator knows whether it exists");
                match self.call(callee, way.received(*arguments).map(length)) {
                    Ending::Success => Flow::Next,
                    Ending::Failure => after(false, handling),
                    Ending::Panic => Flow::Panic,
                }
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
            Statement::Follow(item) => self.followed(item, variables),
            Statement::Repeat(count, body) => self.repeat(*count, body, variables),
            Statement::Choose(then, otherwise) => {
                let branch = if self.decide() { then } else { otherwise };
                self.statements(branch, variables)
            }
            Statement::Test(condition, then, otherwise) => {
                let is_true = self.is_true(condition, &length);
                self.statements(if is_true { then } else { otherwise }, variables)
            }
            Statement::Split(split, slice, name, then, otherwise) => {
                let others = length(*slice).checked_sub(1);
                let Some(others) = others.filter(|_| !matches!(split, Split::One)) else {
                    return self.statements(otherwise, variables);
                };
                variables.push((*name, others));
                let flow = self.statements(then, variables);
                variables.pop();
                flow
            }
            Statement::SplitOrReturn(slice, name, is_success) => {
                let Some(others) = length(*slice).checked_sub(1) else {
                    return Flow::Return(*is_success);
                };
                variables.push((*name, others));
                Flow::Next
            }
            Statement::Index(slice, position) if *position >= length(*slice) => Flow::Panic,
            Statement::Index(..) => Flow::Next,
            Statement::Bind(_, Value::From(slice, count) | Value::Until(slice, count))
                if *count > length(*slice) =>
            {
                Flow::Panic
            }
            Statement::Bind(name, value) => {
                let value = match value {
                    Value::Name(slice)
                    | Value::Typed(slice)
                    | Value::Parenthesized(slice)
                    | Value::Whole(slice) => length(*slice),
                    Value::Tail(slice) => length(*slice).saturating_sub(1),
                    Value::From(slice, count) => length(*slice) - count,
                    Value::Until(_, count) => *count,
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
        let first = index(tc, SLICES);
        let second = (first + 1 + index(tc, SLICES - 1)) % SLICES;
        let parameters = [first, second];
        let mut place = Place {
            names: parameters.to_vec(),
            numbers: Vec::new(),
            answers: Vec::new(),
            loops: 0,
            depth: if can_call { 0 } else { 2 },
            can_call,
        };
        let statements = match index(tc, 16) {
            0 | 1 => place.focused(tc),
            2 | 3 => place.statements(tc, false),
            4 if can_call => place.crowded(tc),
            8.. => place.remembered(tc),
            _ => place.refined(tc),
        };
        Self {
            parameters,
            statements,
        }
    }

    /// Generates a function that visits each element of its first slice once, with a contract that says so.
    ///
    /// Some of the functions contain a mistake.
    #[must_use]
    pub fn draw_visit(tc: &TestCase) -> (Self, Contract) {
        let first = index(tc, SLICES);
        let second = (first + 1 + index(tc, SLICES - 1)) % SLICES;
        let place = Place {
            names: vec![first, second],
            numbers: Vec::new(),
            answers: Vec::new(),
            loops: 0,
            depth: 0,
            can_call: false,
        };
        let statements = place.visit(tc, first, 2);
        let parameters = [first, second];
        let function = Self {
            parameters,
            statements,
        };
        let number = Number {
            constant: 0,
            factors: [1, 0],
        };
        let bound = match index(tc, 5) {
            0 => Bound::AtMost(number),
            1 => Bound::AtLeast(number),
            _ => Bound::Exactly(number),
        };
        let contract = Contract {
            bounds: [[bound, Bound::Unlimited]; 2],
            is_split: false,
            spelling: index(tc, 6),
        };
        (function, contract)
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
            let ending = machine.call(self, lengths);
            Execution {
                lengths,
                ending,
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

fn block(list: &[Statement], callee: &str, loops: usize) -> String {
    let mut source = "{\n".to_owned();
    statements(list, callee, loops, &mut source);
    source + "}"
}

fn followed(item: &Followed, callee: &str, loops: usize) -> String {
    let block = |list: &[Statement], loops: usize| block(list, callee, loops);
    match item {
        Followed::Adapted(is_number, name, adapters, body) => {
            let name = NAMES[*name];
            let adapters: String = adapters.iter().map(|adapter| adapter.render()).collect();
            let iterator = match (is_number, adapters.as_str()) {
                (true, "") => format!("0..{name}"),
                (true, _) => format!("(0..{name}){adapters}"),
                (false, _) => format!("{name}.iter(){adapters}"),
            };
            let body = block(body, loops + 1);
            format!("'l{loops}: for _ in {iterator} {body}\n")
        }
        Followed::Measure(name, slice) => {
            format!("let {} = {}.len();\n", NAMES[*name], NAMES[*slice])
        }
        Followed::Store(name, condition) => {
            format!("let {} = {};\n", NAMES[*name], condition.render())
        }
        Followed::Alias(name, other, false) => {
            format!("let {} = {};\n", NAMES[*name], NAMES[*other])
        }
        Followed::Alias(name, other, true) => {
            format!("let {} = ({});\n", NAMES[*name], NAMES[*other])
        }
        Followed::Select(subject, arms, otherwise) => {
            let mut source = match subject {
                Subject::Slice(name) | Subject::Number(name) => {
                    format!("match {} {{\n", NAMES[*name])
                }
                Subject::Length(name) => format!("match {}.len() {{\n", NAMES[*name]),
            };
            for Arm {
                pattern,
                guard,
                body,
            } in arms
            {
                source += &pattern.render();
                if let Some(guard) = guard {
                    let _ = write!(source, " if {}", guard.render());
                }
                let _ = writeln!(source, " => {}", block(body, loops));
            }
            source + &format!("_ => {}\n}}\n", block(otherwise, loops))
        }
        Followed::Destructure(first, slice, pattern, [then, otherwise]) => format!(
            "if {}let {} = {} {} else {}\n",
            first
                .as_ref()
                .map_or_else(String::new, |first| format!("{} && ", first.render())),
            pattern.render(),
            NAMES[*slice],
            block(then, loops),
            block(otherwise, loops),
        ),
        Followed::DestructureOrReturn(slice, pattern, is_success) => format!(
            "let {} = {} else {{ return {}(()); }};\n",
            pattern.render(),
            NAMES[*slice],
            if *is_success { "Ok" } else { "Err" },
        ),
    }
}

fn statement(item: &Statement, callee: &str, loops: usize, source: &mut String) {
    let perform = |operation: &str, handling: &Handling| match handling {
        Handling::Ignore => format!("let _ = {operation}.await;\n"),
        Handling::Propagate => format!("{operation}.await?;\n"),
    };
    let block = |list: &[Statement], loops: usize| block(list, callee, loops);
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
        Statement::Follow(item) => followed(item, callee, loops),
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
        Statement::Test(condition, then, otherwise) => format!(
            "if {} {} else {}\n",
            condition.render(),
            block(then, loops),
            block(otherwise, loops),
        ),
        Statement::Split(split, slice, name, then, otherwise) => {
            let names = [slice, name].map(|name| NAMES[*name]);
            split.render(names, [block(then, loops), block(otherwise, loops)])
        }
        Statement::SplitOrReturn(slice, name, is_success) => {
            let [slice, name] = [slice, name].map(|name| NAMES[*name]);
            let result = if *is_success { "Ok" } else { "Err" };
            format!(
                "let Some((_, {name})) = {slice}.split_last() else {{ return {result}(()); }};\n"
            )
        }
        Statement::Index(slice, position) => {
            format!("let _ = &{}[{position}];\n", NAMES[*slice])
        }
        Statement::Bind(name, value) => format!("let {}{};\n", NAMES[*name], value.render()),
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

    /// Whether more of these effects could still lead to an allowed number.
    fn allows_more(self, count: usize, lengths: [usize; 2]) -> bool {
        match self {
            Self::Exactly(number) | Self::AtMost(number) => count <= number.value(lengths),
            Self::AtLeast(_) | Self::Unlimited => true,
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
        let is_relevant = |execution: &&Execution| match execution.ending {
            Ending::Success => outcome != Some(1),
            Ending::Failure => outcome != Some(0),
            Ending::Panic => false,
        };
        let observed = executions.iter().filter(is_relevant);
        let observed = observed.map(|execution| (execution.lengths, execution.count(label)));
        around(&observed.collect::<Vec<_>>())
    }

    /// Generates a contract that restricts one effect, usually a little too much.
    ///
    /// The numbers can also be right, and only the kind of the bound wrong: the greatest number is not exact if one
    /// of the branches does less.
    #[must_use]
    pub fn draw(tc: &TestCase, executions: &[Execution]) -> Self {
        let occurs = |label: &usize| executions.iter().any(|other| other.count(*label) > 0);
        let labels: Vec<_> = (0..LABELS).filter(occurs).collect();
        let label = match labels.as_slice() {
            [] => index(tc, LABELS),
            labels => labels[index(tc, labels.len())],
        };
        let outcome = index(tc, 3).checked_sub(1);
        let (mut least, mut greatest) = Self::observed(executions, outcome, label);
        let (part, change) = (index(tc, 3), index(tc, 7));
        match change {
            0..3 => {}
            3 | 4 => {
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
    ///
    /// A function that panics must not have exceeded the contract until then, for at least one of the outcomes that
    /// it could have had.
    #[must_use]
    pub fn allows(&self, execution: &Execution) -> bool {
        let is_allowed = |outcome: usize, allows: fn(Bound, usize, [usize; 2]) -> bool| {
            let mut bounds = self.bounds[outcome].into_iter().enumerate();
            bounds.all(|(label, bound)| allows(bound, execution.count(label), execution.lengths))
        };
        match execution.ending {
            Ending::Success => is_allowed(0, Bound::allows),
            Ending::Failure => is_allowed(1, Bound::allows),
            Ending::Panic => (0..2).any(|outcome| is_allowed(outcome, Bound::allows_more)),
        }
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
