//! Programs with loops over a window of a slice, and contracts with `min` and `saturating_sub`.
//!
//! [`Function::run`] visits real slices with the iterators of the standard library, and [`Number::value`]
//! calculates with real lengths. Neither of them knows how `efekt` normalizes or compares such numbers. Every limit
//! is small, so that the lengths up to [`LENGTH`] are on both sides of each sum of them. [`LARGE`] is for what
//! grows.

use std::fmt::{self, Write as _};

use hegel::{TestCase, generators as gs};

/// The number of effects.
pub const LABELS: usize = 2;

/// All lengths up to this one are tried for each slice.
const LENGTH: usize = 17;

/// A length that is greater than each constant in a contract.
const LARGE: usize = 150;

const METHODS: [&str; LABELS] = ["read", "write"];

/// What the values of the constants are. Their names say something else.
const VALUES: [usize; 10] = [3, 9, 0, 6, 1, 8, 2, 7, 5, 4];

/// Where a program can find the constants.
const SPELLINGS: [&str; 3] = ["limits", "sizes", "Limits"];

/// Stands for a number that is a literal.
const LITERAL: usize = SPELLINGS.len();

/// What both crates need to find the constants.
pub const IMPORTS: &str = "use limits as sizes;\n";

/// Constants in a module and of a type.
#[must_use]
pub fn constants() -> String {
    let mut constants = String::new();
    for (index, value) in VALUES.iter().enumerate() {
        let _ = writeln!(constants, "pub const C{index}: usize = {value};");
    }
    format!("pub mod limits {{ {constants} }}\npub struct Limits;\nimpl Limits {{ {constants} }}\n")
}

fn below(tc: &TestCase, end: usize) -> usize {
    tc.draw_silent(gs::integers::<usize>().min_value(0).max_value(end - 1))
}

/// A literal or a constant.
#[derive(Clone, Copy, Debug)]
struct Amount {
    value: usize,
    spelling: usize,
}

impl Amount {
    fn draw(tc: &TestCase) -> Self {
        Self {
            value: [1, 2, 3, 5, 0, 4][below(tc, 6)],
            spelling: below(tc, 2 * SPELLINGS.len()),
        }
    }

    const fn literal(value: usize) -> Self {
        Self {
            value,
            spelling: LITERAL,
        }
    }

    /// The module or the type of the constant that stands for the number, unless it is a literal.
    fn path(self) -> Option<&'static str> {
        SPELLINGS.get(self.spelling).copied()
    }
}

impl fmt::Display for Amount {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let index = VALUES.iter().position(|value| *value == self.value);
        match self.path().zip(index) {
            Some((path, index)) => write!(formatter, "{path}::C{index}"),
            None => write!(formatter, "{}", self.value),
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum Adapter {
    Skip(Amount),
    Take(Amount),
    /// Leaves out the elements that are odd.
    Filter,
}

/// How a function makes sure that a part of a slice exists.
#[derive(Clone, Copy, Debug)]
enum Guard {
    /// It returns before.
    Return,
    /// It does nothing with the part.
    Condition,
    /// It uses a pattern for the slice.
    Pattern,
    /// It does not, and panics.
    Nothing,
}

#[derive(Clone, Debug)]
enum Statement {
    /// Performs an effect, possibly with `?`.
    Operate(usize, bool),
    Loop {
        variable: usize,
        is_reversed: bool,
        adapters: Vec<Adapter>,
        body: Vec<Self>,
    },
    Repeat(Amount, Vec<Self>),
    /// Calls the function in the other crate with two slices, possibly with `?`.
    Call([usize; 2], bool),
    /// Uses a part of a slice, which is one more variable.
    Part {
        variable: usize,
        skipped: usize,
        guard: Guard,
        body: Vec<Self>,
    },
}

/// A function with two slices.
#[derive(Clone, Debug)]
pub struct Function {
    body: Vec<Statement>,
    names: [&'static str; 2],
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

/// What a function does for certain arguments.
#[derive(Clone, Debug)]
pub struct Execution {
    lengths: [usize; 2],
    ending: Ending,
    counts: [usize; LABELS],
}

/// Counts effects while a function runs.
struct Run<'a> {
    helper: Option<&'a Function>,
    counts: [usize; LABELS],
    /// The effect that fails.
    failing: Option<usize>,
}

impl Run<'_> {
    /// Runs a body several times.
    ///
    /// Nothing in it depends on the element. So once no effect can fail anymore, each iteration does the same as the
    /// one before.
    fn repeat(
        &mut self,
        count: usize,
        body: &[Statement],
        variables: &[&[u64]],
    ) -> Result<(), Ending> {
        for index in 0..count {
            let before = self.counts;
            let can_fail = self
                .failing
                .is_some_and(|failing| before.iter().sum::<usize>() < failing);
            self.block(body, variables)?;
            if !can_fail {
                for (total, before) in self.counts.iter_mut().zip(before) {
                    *total += (*total - before) * (count - index - 1);
                }
                break;
            }
        }
        Ok(())
    }

    fn block(&mut self, statements: &[Statement], variables: &[&[u64]]) -> Result<(), Ending> {
        for statement in statements {
            match statement {
                Statement::Operate(label, is_tried) => {
                    self.counts[*label] += 1;
                    let is_failing = self.failing == Some(self.counts.iter().sum());
                    if is_failing && *is_tried {
                        return Err(Ending::Failure);
                    }
                }
                Statement::Loop {
                    variable,
                    is_reversed,
                    adapters,
                    body,
                } => {
                    let slice = variables[*variable].iter();
                    let mut iterator: Box<dyn Iterator<Item = &u64>> = if *is_reversed {
                        Box::new(slice.rev())
                    } else {
                        Box::new(slice)
                    };
                    for adapter in adapters {
                        iterator = match adapter {
                            Adapter::Skip(count) => Box::new(iterator.skip(count.value)),
                            Adapter::Take(count) => Box::new(iterator.take(count.value)),
                            Adapter::Filter => Box::new(iterator.filter(|id| **id % 2 == 0)),
                        };
                    }
                    self.repeat(iterator.count(), body, variables)?;
                }
                Statement::Repeat(count, body) => self.repeat(count.value, body, variables)?,
                Statement::Call(arguments, is_tried) => {
                    let helper = self.helper.expect("only the second crate calls something");
                    let arguments = arguments.map(|variable| variables[variable]);
                    match self.block(&helper.body, &arguments) {
                        Err(Ending::Panic) => return Err(Ending::Panic),
                        Err(Ending::Failure) if *is_tried => return Err(Ending::Failure),
                        _ => {}
                    }
                }
                Statement::Part {
                    variable,
                    skipped,
                    guard,
                    body,
                } => {
                    if let Some(part) = variables[*variable].get(*skipped..) {
                        let mut variables = variables.to_vec();
                        variables.push(part);
                        self.block(body, &variables)?;
                    } else {
                        match guard {
                            Guard::Return => return Err(Ending::Success),
                            Guard::Condition | Guard::Pattern => {}
                            Guard::Nothing => return Err(Ending::Panic),
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

/// Draws the statements of a function.
struct Writer<'a> {
    tc: &'a TestCase,
    can_call: bool,
    size: usize,
}

impl Writer<'_> {
    fn is(&self) -> bool {
        self.tc.draw_silent(gs::booleans())
    }

    fn block(&mut self, variables: usize, depth: usize) -> Vec<Statement> {
        let length = 1 + below(self.tc, 2);
        let statements = (0..length).map(|_| self.statement(variables, depth));
        statements.collect()
    }

    fn statement(&mut self, variables: usize, depth: usize) -> Statement {
        self.size += 1;
        let choices = if depth == 0 || self.size > 7 { 1 } else { 9 };
        let choice = below(self.tc, choices);
        if choice == 0 {
            let is_tried = self.is() && self.is();
            return Statement::Operate(below(self.tc, LABELS), is_tried);
        }
        let variable = below(self.tc, variables);
        match choice {
            1 => Statement::Repeat(Amount::draw(self.tc), self.block(variables, depth - 1)),
            2 | 3 if self.can_call => {
                let second = below(self.tc, variables);
                Statement::Call([variable, second], self.is())
            }
            4 if variables < 4 => {
                let guards = [
                    Guard::Return,
                    Guard::Condition,
                    Guard::Pattern,
                    Guard::Nothing,
                ];
                Statement::Part {
                    variable,
                    skipped: 1 + below(self.tc, 2),
                    guard: guards[below(self.tc, guards.len())],
                    body: self.block(variables + 1, depth - 1),
                }
            }
            _ => {
                let count = [1, 2, 1, 2, 0, 3][below(self.tc, 6)];
                let adapters = (0..count).map(|_| match below(self.tc, 9) {
                    0..4 => Adapter::Take(Amount::draw(self.tc)),
                    4..8 => Adapter::Skip(Amount::draw(self.tc)),
                    _ => Adapter::Filter,
                });
                Statement::Loop {
                    variable,
                    adapters: adapters.collect(),
                    is_reversed: self.is() && self.is(),
                    body: self.block(variables, depth - 1),
                }
            }
        }
    }
}

/// Whether a statement or something in it has a property.
fn any(statements: &[Statement], is: &dyn Fn(&Statement) -> bool) -> bool {
    statements.iter().any(|statement| {
        is(statement)
            || match statement {
                Statement::Loop { body, .. }
                | Statement::Repeat(_, body)
                | Statement::Part { body, .. } => any(body, is),
                Statement::Operate(..) | Statement::Call(..) => false,
            }
    })
}

impl Function {
    /// Draws a function. With `can_call`, it can call the one in the other crate.
    pub fn draw(tc: &TestCase, can_call: bool) -> Self {
        let mut writer = Writer {
            tc,
            can_call,
            size: 0,
        };
        let names = ["items", "others"];
        let [first, second] = names;
        Self {
            body: writer.block(2, 2),
            names: if writer.is() { names } else { [second, first] },
        }
    }

    /// Everything that the function can do for slices of the lengths that are tried.
    #[must_use]
    pub fn run(&self, helper: Option<&Self>) -> Vec<Execution> {
        let has = |is: &dyn Fn(&Statement) -> bool| {
            any(&self.body, is) || helper.is_some_and(|helper| any(&helper.body, is))
        };
        let has_filter = has(&|statement| match statement {
            Statement::Loop { adapters, .. } => adapters
                .iter()
                .any(|adapter| matches!(adapter, Adapter::Filter)),
            _ => false,
        });
        let can_fail = has(&|statement| {
            matches!(
                statement,
                Statement::Operate(_, true) | Statement::Call(_, true)
            )
        });
        let elements: &[fn(u64) -> u64] = if has_filter {
            &[|_| 0, |_| 1, |index| index]
        } else {
            &[|_| 0]
        };
        let failing: &[_] = if can_fail {
            &[None, Some(1), Some(2), Some(3), Some(5), Some(9)]
        } else {
            &[None]
        };
        let lengths = || (0..=LENGTH).chain([LARGE]);
        let mut executions = Vec::new();
        for element in elements {
            let elements: Vec<_> = (0..).map(element).take(LARGE).collect();
            for lengths in lengths().flat_map(|first| lengths().map(move |second| [first, second]))
            {
                for failing in failing {
                    let mut run = Run {
                        helper,
                        counts: [0; LABELS],
                        failing: *failing,
                    };
                    let ending = run.block(&self.body, &lengths.map(|length| &elements[..length]));
                    executions.push(Execution {
                        lengths,
                        ending: ending.err().unwrap_or(Ending::Success),
                        counts: run.counts,
                    });
                }
            }
        }
        executions
    }

    /// Writes the function. `helper` is the name of the one that it calls.
    #[must_use]
    pub fn render(&self, name: &str, contract: &Contract, helper: &str) -> String {
        let [first, second] = self.names;
        let contract = contract.render(self.names);
        let mut source = format!(
            "#[effect]\n#[requires(Store)]\n#[effects({contract})]\n\
             pub async fn {name}({first}: &[u64], {second}: &[u64]) -> Result<(), ()> {{\n"
        );
        let variables = self.names.map(str::to_owned);
        write_block(&mut source, &self.body, &variables, helper);
        source.push_str("Ok(())\n}\n");
        source
    }
}

fn write_block(source: &mut String, statements: &[Statement], variables: &[String], helper: &str) {
    let result = |is_tried: bool| {
        if is_tried {
            ("", "?")
        } else {
            ("let _ = ", "")
        }
    };
    for statement in statements {
        let _ = match statement {
            Statement::Operate(label, is_tried) => {
                let (before, after) = result(*is_tried);
                let method = METHODS[*label];
                writeln!(source, "{before}env.store().{method}().await{after};")
            }
            Statement::Loop {
                variable,
                is_reversed,
                adapters,
                body,
            } => {
                let _ = write!(source, "for _ in {}.iter()", variables[*variable]);
                source.push_str(if *is_reversed { ".rev()" } else { "" });
                for adapter in adapters {
                    let _ = match adapter {
                        Adapter::Skip(count) => write!(source, ".skip({count})"),
                        Adapter::Take(count) => write!(source, ".take({count})"),
                        Adapter::Filter => write!(source, ".filter(|id| **id % 2 == 0)"),
                    };
                }
                source.push_str(" {\n");
                write_block(source, body, variables, helper);
                writeln!(source, "}}")
            }
            Statement::Repeat(count, body) => {
                let _ = writeln!(source, "for _ in 0..{count} {{");
                write_block(source, body, variables, helper);
                writeln!(source, "}}")
            }
            Statement::Call(arguments, is_tried) => {
                let (before, after) = result(*is_tried);
                let [first, second] = arguments.map(|variable| &variables[variable]);
                writeln!(source, "{before}{helper}({first}, {second}).await{after};")
            }
            Statement::Part {
                variable,
                skipped,
                guard,
                body,
            } => {
                let (slice, part) = (&variables[*variable], format!("part{}", variables.len()));
                let _ = match guard {
                    Guard::Return => writeln!(
                        source,
                        "if {slice}.len() < {skipped} {{ return Ok(()); }}\n\
                         {{ let {part} = &{slice}[{skipped}..];"
                    ),
                    Guard::Condition => writeln!(
                        source,
                        "if {slice}.len() >= {skipped} {{ let {part} = &{slice}[{skipped}..];"
                    ),
                    Guard::Pattern => {
                        let skipped = "_, ".repeat(*skipped);
                        writeln!(source, "if let [{skipped}{part} @ ..] = {slice} {{")
                    }
                    Guard::Nothing => {
                        writeln!(source, "{{ let {part} = &{slice}[{skipped}..];")
                    }
                };
                let variables = [variables, &[part]].concat();
                write_block(source, body, &variables, helper);
                writeln!(source, "}}")
            }
        };
    }
}

/// `factor * length.saturating_sub(skipped).min(limit)`
#[derive(Clone, Copy, Debug)]
struct Window {
    slice: usize,
    skipped: Amount,
    limit: Option<Amount>,
    factor: usize,
    /// Whether `min` comes before `saturating_sub`.
    is_reversed: bool,
}

/// A number that depends on the lengths.
#[derive(Clone, Debug, Default)]
pub struct Number {
    constant: usize,
    windows: Vec<Window>,
}

impl Number {
    fn value(&self, lengths: [usize; 2]) -> usize {
        let windows = self.windows.iter().map(|window| {
            let length = lengths[window.slice].saturating_sub(window.skipped.value);
            let limit = window.limit.map_or(length, |limit| limit.value);
            length.min(limit) * window.factor
        });
        windows.sum::<usize>() + self.constant
    }

    fn render(&self, names: [&str; 2]) -> String {
        let mut terms = Vec::new();
        for window in &self.windows {
            let mut term = format!("{}.len()", names[window.slice]);
            let skipped = window.skipped;
            match window.limit {
                Some(limit) if window.is_reversed => {
                    let _ = write!(term, ".min({skipped} + {limit}).saturating_sub({skipped})");
                }
                limit => {
                    if skipped.value > 0 || window.is_reversed {
                        let _ = write!(term, ".saturating_sub({skipped})");
                    }
                    if let Some(limit) = limit {
                        let _ = write!(term, ".min({limit})");
                    }
                }
            }
            if window.factor != 1 {
                let _ = write!(term, " * {}", window.factor);
            }
            terms.push(term);
        }
        if self.constant > 0 || terms.is_empty() {
            terms.push(self.constant.to_string());
        }
        terms.join(" + ")
    }

    fn add(&mut self, other: &Self, factor: usize) {
        self.constant += other.constant * factor;
        let windows = other.windows.iter().filter(|_| factor > 0);
        self.windows.extend(windows.map(|window| Window {
            factor: window.factor * factor,
            ..*window
        }));
    }

    /// The greatest value, if there is one.
    fn greatest(&self) -> Option<usize> {
        let windows = self.windows.iter();
        let windows = windows.map(|window| Some(window.limit?.value * window.factor));
        Some(windows.sum::<Option<usize>>()? + self.constant)
    }

    /// Changes one part of the number, mostly by 1.
    fn change(&mut self, tc: &TestCase) {
        let change = |number: &mut usize| {
            *number = if tc.draw_silent(gs::booleans()) {
                *number + 1
            } else {
                number.saturating_sub(1)
            };
        };
        let count = self.windows.len();
        if count == 0 {
            return change(&mut self.constant);
        }
        let index = below(tc, count);
        let window = &mut self.windows[index];
        match below(tc, 7) {
            0 => change(&mut self.constant),
            1 => change(&mut window.factor),
            2 => window.slice = 1 - window.slice,
            3 => window.limit = None,
            4 => change(&mut window.skipped.value),
            _ => match &mut window.limit {
                Some(limit) => change(&mut limit.value),
                None => window.limit = Some(Amount::draw(tc)),
            },
        }
    }
}

#[derive(Clone, Debug)]
enum Bound {
    Exactly(Number),
    AtMost(Number),
    AtLeast(Number),
    /// Between the constant part and the whole number.
    Between(Number),
    Unlimited,
}

impl Bound {
    fn allows(&self, count: usize, lengths: [usize; 2]) -> bool {
        match self {
            Self::Exactly(number) => count == number.value(lengths),
            Self::AtMost(number) => count <= number.value(lengths),
            Self::AtLeast(number) => count >= number.value(lengths),
            Self::Between(number) => (number.constant..=number.value(lengths)).contains(&count),
            Self::Unlimited => true,
        }
    }

    /// Whether more of these effects could still lead to an allowed number.
    fn allows_more(&self, count: usize, lengths: [usize; 2]) -> bool {
        match self {
            Self::Exactly(number) | Self::AtMost(number) | Self::Between(number) => {
                count <= number.value(lengths)
            }
            Self::AtLeast(_) | Self::Unlimited => true,
        }
    }

    fn render(&self, names: [&str; 2]) -> String {
        match self {
            Self::Exactly(number) => format!("exactly({})", number.render(names)),
            Self::AtMost(number) => format!("at_most({})", number.render(names)),
            Self::AtLeast(number) => format!("at_least({})", number.render(names)),
            Self::Between(number) => {
                format!("between({}, {})", number.constant, number.render(names))
            }
            Self::Unlimited => "unlimited".to_owned(),
        }
    }

    const fn number(&self) -> Option<&Number> {
        match self {
            Self::Exactly(number) | Self::AtMost(number) | Self::Between(number) => Some(number),
            Self::AtLeast(_) | Self::Unlimited => None,
        }
    }
}

/// How often each effect occurs.
#[derive(Clone, Debug)]
pub struct Contract {
    /// The bounds if the function returns `Ok`, and if it returns `Err`.
    bounds: [[Bound; LABELS]; 2],
    is_split: bool,
}

/// What a variable stands for: the slice, and how many of its elements are left out.
type Variable = (usize, usize);

/// What a function could do at most, without knowing how `efekt` finds that out. This is only a guess, which makes
/// it likely that a contract is almost right.
fn guess(
    statements: &[Statement],
    variables: &[Variable],
    label: usize,
    helper: Option<&Contract>,
) -> Option<Number> {
    let mut sum = Number::default();
    for statement in statements {
        match statement {
            Statement::Operate(other, _) => sum.constant += usize::from(*other == label),
            Statement::Loop {
                variable,
                adapters,
                body,
                ..
            } => {
                let (slice, mut skipped) = variables[*variable];
                let mut limit: Option<Amount> = None;
                let mut spelling = LITERAL;
                for adapter in adapters {
                    match adapter {
                        Adapter::Skip(count) => {
                            let others = limit.map(|limit| limit.value.saturating_sub(count.value));
                            limit = others.map(Amount::literal);
                            skipped += count.value;
                            spelling = count.spelling;
                        }
                        Adapter::Take(count) => {
                            let is_less = limit.is_none_or(|limit| count.value < limit.value);
                            limit = if is_less { Some(*count) } else { limit };
                        }
                        Adapter::Filter => {}
                    }
                }
                let body = guess(body, variables, label, helper)?;
                let window = Window {
                    slice,
                    skipped: Amount {
                        value: skipped,
                        spelling,
                    },
                    limit,
                    factor: 1,
                    is_reversed: false,
                };
                match (body.greatest(), limit) {
                    (Some(0), _) => {}
                    (Some(factor), _) if body.windows.is_empty() || limit.is_none() => {
                        sum.windows.push(Window { factor, ..window });
                    }
                    (_, Some(limit)) => sum.add(&body, limit.value),
                    _ => return None,
                }
            }
            Statement::Repeat(count, body) => {
                sum.add(&guess(body, variables, label, helper)?, count.value);
            }
            Statement::Call(arguments, _) => {
                let mut number = helper?.bounds[0][label].number()?.clone();
                for window in &mut number.windows {
                    let (slice, skipped) = variables[arguments[window.slice]];
                    window.slice = slice;
                    window.skipped.value += skipped;
                }
                sum.add(&number, 1);
            }
            Statement::Part {
                variable,
                skipped,
                body,
                ..
            } => {
                let (slice, before) = variables[*variable];
                let variables = [variables, &[(slice, before + skipped)]].concat();
                sum.add(&guess(body, &variables, label, helper)?, 1);
            }
        }
    }
    Some(sum)
}

impl Contract {
    /// Draws a contract for a function. Only a few are wrong if other functions depend on it.
    pub fn draw(tc: &TestCase, function: &Function, helper: Option<&Self>) -> Self {
        let is = || tc.draw_silent(gs::booleans());
        let is_helper = helper.is_none();
        let can_fail = any(&function.body, &|statement| {
            matches!(
                statement,
                Statement::Operate(_, true) | Statement::Call(_, true)
            )
        });
        let is_split = can_fail && below(tc, 3) > 0;
        let changed = if is_helper && below(tc, 8) > 0 {
            LABELS
        } else {
            below(tc, 2 * LABELS)
        };
        let success: [Bound; LABELS] = std::array::from_fn(|label| {
            let Some(mut number) = guess(&function.body, &[(0, 0), (1, 0)], label, helper) else {
                return Bound::Unlimited;
            };
            if changed == label {
                number.change(tc);
            }
            for window in &mut number.windows {
                window.is_reversed = is() && is();
            }
            match below(tc, 8) {
                0..=4 if is_split || !can_fail => Bound::Exactly(number),
                5 => Bound::AtLeast(number),
                6 => Bound::Between(number),
                _ => Bound::AtMost(number),
            }
        });
        let failure = success.clone().map(|bound| match bound {
            Bound::Exactly(number) | Bound::Between(number) if is_split => Bound::AtMost(number),
            other => other,
        });
        let contract = Self {
            bounds: [success, failure],
            is_split,
        };
        if is_helper && below(tc, 8) > 0 {
            contract.around(function)
        } else {
            contract
        }
    }

    /// Replaces the bounds that the function can violate.
    fn around(mut self, function: &Function) -> Self {
        let executions = function.run(None);
        for label in 0..LABELS {
            let is_allowed = |contract: &Self, execution: &Execution| {
                let mut single = contract.clone();
                for bounds in &mut single.bounds {
                    bounds[1 - label] = Bound::Unlimited;
                }
                single.allows(execution)
            };
            let weaker: [fn(Bound) -> Bound; 2] = [
                |bound| match bound {
                    Bound::Exactly(number) | Bound::Between(number) => Bound::AtMost(number),
                    other => other,
                },
                |_| Bound::Unlimited,
            ];
            for weaker in weaker {
                if executions
                    .iter()
                    .all(|execution| is_allowed(&self, execution))
                {
                    break;
                }
                for bounds in &mut self.bounds {
                    bounds[label] = weaker(bounds[label].clone());
                }
            }
        }
        self
    }

    /// Whether a function is allowed to do this.
    ///
    /// A function that panics must not have exceeded the contract until then, for at least one of the outcomes that
    /// it could have had.
    #[must_use]
    pub fn allows(&self, execution: &Execution) -> bool {
        let Execution {
            lengths,
            ending,
            counts,
        } = execution;
        let is_allowed = |outcome: usize, allows: fn(&Bound, usize, [usize; 2]) -> bool| {
            let mut bounds = self.bounds[outcome].iter().zip(counts);
            bounds.all(|(bound, count)| allows(bound, *count, *lengths))
        };
        match ending {
            Ending::Success => is_allowed(0, Bound::allows),
            Ending::Failure => is_allowed(1, Bound::allows),
            Ending::Panic => (0..2).any(|outcome| is_allowed(outcome, Bound::allows_more)),
        }
    }

    fn render(&self, names: [&str; 2]) -> String {
        let [success, failure] = self.bounds.each_ref().map(|bounds| {
            let [read, write] = bounds.each_ref().map(|bound| bound.render(names));
            format!("Read = {read}, Write = {write}")
        });
        if self.is_split {
            format!("on_ok({success}), on_err({failure})")
        } else {
            success
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_what_their_source_says() {
        let window = |is_reversed| Window {
            slice: 1,
            skipped: Amount::literal(2),
            limit: Some(Amount {
                value: 3,
                spelling: 1,
            }),
            factor: 2,
            is_reversed,
        };
        let number = |is_reversed| Number {
            constant: 1,
            windows: vec![window(is_reversed)],
        };
        let source = |is_reversed| number(is_reversed).render(["a", "b"]);
        assert_eq!(
            source(false),
            "b.len().saturating_sub(2).min(sizes::C0) * 2 + 1"
        );
        assert_eq!(
            source(true),
            "b.len().min(2 + sizes::C0).saturating_sub(2) * 2 + 1"
        );
        for length in 0..9_usize {
            let expected = length.saturating_sub(2).min(3) * 2 + 1;
            assert_eq!(number(true).value([7, length]), expected);
        }
        assert_eq!(number(true).greatest(), Some(7));
    }

    #[test]
    fn a_function_visits_the_elements_of_its_windows() {
        let adapters = vec![
            Adapter::Skip(Amount::literal(1)),
            Adapter::Take(Amount::literal(3)),
        ];
        let function = Function {
            body: vec![Statement::Part {
                variable: 0,
                skipped: 2,
                guard: Guard::Return,
                body: vec![Statement::Loop {
                    variable: 2,
                    is_reversed: false,
                    adapters,
                    body: vec![Statement::Operate(1, false)],
                }],
            }],
            names: ["a", "b"],
        };
        for execution in function.run(None) {
            let [length, _] = execution.lengths;
            assert_eq!(execution.ending, Ending::Success);
            assert_eq!(execution.counts, [0, length.saturating_sub(3).min(3)]);
        }
    }
}
