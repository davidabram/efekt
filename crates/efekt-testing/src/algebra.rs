//! Terms and flows of grades, and what they mean.
//!
//! A [`Term`] uses the arithmetic with types in `efekt`, and a [`Flow`] the functions that
//! `#[effect]` calls. Both are compared with intervals of ordinary numbers.

use std::fmt::Write as _;

use hegel::{TestCase, generators as gs};

use crate::contract::{Bound, Contract};
use crate::program::{LABEL_NAMES, LABELS};

/// Stands for no limit.
pub const WITHOUT_LIMIT: usize = usize::MAX;

/// The greatest numbers have this many digits.
const DIGITS: usize = 6;

/// A number, or a calculation.
#[derive(Clone, Debug, PartialEq, Eq)]
#[expect(missing_docs, reason = "the names say it")]
pub enum Term {
    Number(usize),
    Sum(Box<Self>, Box<Self>),
    Min(Box<Self>, Box<Self>),
    Max(Box<Self>, Box<Self>),
    Repeat(Box<Self>),
    /// The first factor has a value, not no limit.
    Product(usize, Box<Self>),
}

impl Term {
    /// Generates a term.
    #[must_use]
    pub fn draw(tc: &TestCase, depth: u8) -> Self {
        let choice = if depth == 0 { 0 } else { number(tc, 8) };
        let part = || Box::new(Self::draw(tc, depth - 1));
        match choice {
            7 | 8 => Self::Product(iterations(tc), part()),
            0 | 1 => Self::Number(count(tc)),
            2 | 3 => Self::Sum(part(), part()),
            4 => Self::Min(part(), part()),
            5 => Self::Max(part(), part()),
            _ => Self::Repeat(part()),
        }
    }

    /// The value according to ordinary arithmetic, or nothing if there is no limit.
    ///
    /// Products of products can be greater than a [`usize`].
    #[must_use]
    pub fn value(&self) -> Option<u128> {
        match self {
            Self::Number(number) => value(*number),
            Self::Sum(left, right) => Some(left.value()? + right.value()?),
            Self::Min(left, right) => match (left.value(), right.value()) {
                (Some(left), Some(right)) => Some(left.min(right)),
                (left, right) => left.or(right),
            },
            Self::Max(left, right) => Some(left.value()?.max(right.value()?)),
            Self::Repeat(term) => term.value().filter(|value| *value == 0),
            Self::Product(0, _) => Some(0),
            Self::Product(number, term) => Some(value(*number)? * term.value()?),
        }
    }

    /// The type of the term.
    #[must_use]
    pub fn render(&self) -> String {
        match self {
            Self::Number(number) => self::render(value(*number)),
            Self::Sum(left, right) => format!("Sum<{}, {}>", left.render(), right.render()),
            Self::Min(left, right) => format!("Min<{}, {}>", left.render(), right.render()),
            Self::Max(left, right) => format!("Max<{}, {}>", left.render(), right.render()),
            Self::Repeat(term) => format!("<{} as Repeat>::Output", term.render()),
            Self::Product(number, term) => {
                format!(
                    "Product<{}, {}>",
                    self::render(value(*number)),
                    term.render()
                )
            }
        }
    }
}

/// Generates a pair of terms that are equal by a law, for arbitrary terms in it.
#[must_use]
pub fn draw_law(tc: &TestCase) -> (&'static str, Term, Term) {
    type Operator = fn(Box<Term>, Box<Term>) -> Term;
    let term = || Term::draw(tc, 1);
    let (a, b, c) = (term(), term(), term());
    let apply = |operator: Operator, left: &Term, right: &Term| {
        operator(Box::new(left.clone()), Box::new(right.clone()))
    };
    let repeat = |term: Term| Term::Repeat(Box::new(term));
    let operators: [Operator; 3] = [Term::Sum, Term::Min, Term::Max];
    let operator = operators[number(tc, 2)];
    let bound = operators[1 + number(tc, 1)];
    let times = |number: usize, term: &Term| Term::Product(number, Box::new(term.clone()));
    let (few, many) = (iterations(tc), iterations(tc));
    match number(tc, 13) {
        8 => ("no iteration", times(0, &a), Term::Number(0)),
        9 => ("one iteration", times(1, &a), a),
        10 => {
            let left = times(few + many, &a);
            let right = apply(Term::Sum, &times(few, &a), &times(many, &a));
            ("some iterations after others", left, right)
        }
        11 => {
            let left = times(few, &times(many, &a));
            ("nested iterations", left, times(few * many, &a))
        }
        12 => {
            let left = times(many, &apply(operator, &a, &b));
            let right = apply(operator, &times(many, &a), &times(many, &b));
            ("iterations of a combination", left, right)
        }
        13 => {
            let sum = (0..few % 5).map(|_| a.clone());
            let sum = sum.reduce(|sum, term| apply(Term::Sum, &sum, &term));
            let sum = sum.unwrap_or(Term::Number(0));
            ("a sum of iterations", times(few % 5, &a), sum)
        }
        0 => (
            "commutative",
            apply(operator, &a, &b),
            apply(operator, &b, &a),
        ),
        1 => {
            let left = apply(operator, &apply(operator, &a, &b), &c);
            let right = apply(operator, &a, &apply(operator, &b, &c));
            ("associative", left, right)
        }
        2 => ("neutral", apply(Term::Sum, &a, &Term::Number(0)), a),
        3 => ("idempotent", apply(bound, &a, &a), a),
        4 => {
            let left = apply(Term::Sum, &a, &apply(bound, &b, &c));
            let sum = |term| apply(Term::Sum, &a, term);
            ("distributive", left, apply(bound, &sum(&b), &sum(&c)))
        }
        5 => (
            "absorbing",
            apply(Term::Max, &a, &apply(Term::Min, &a, &b)),
            a,
        ),
        6 => {
            let left = repeat(apply(Term::Sum, &a, &b));
            let right = apply(Term::Sum, &repeat(a), &repeat(b));
            ("repeated sum", left, right)
        }
        _ => {
            let once = repeat(a);
            ("repeated twice", repeat(once.clone()), once)
        }
    }
}

fn value(number: usize) -> Option<u128> {
    (number != WITHOUT_LIMIT).then_some(number as u128)
}

/// The type of a number. The digits are in reverse, as `Times<2, Times<1>>` for 12.
#[must_use]
pub fn render(number: Option<u128>) -> String {
    let Some(number) = number else {
        return "WithoutLimit".to_owned();
    };
    let tens = match number / 10 {
        0 => String::new(),
        tens => format!(", {}", render(Some(tens))),
    };
    format!("Times<{}{tens}>", number % 10)
}

/// The effects of an operation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Grade {
    /// A list of labels with their bounds.
    List(Vec<(usize, Bound)>),
    /// One after the other.
    Then(Box<Self>, Box<Self>),
    /// Once or not at all.
    Optional(Box<Self>),
}

/// A part of a function.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// An operation.
    Once(Grade),
    /// A `for` that completes this number of iterations, or an unknown one.
    Loop(Option<usize>, Vec<Self>),
    /// Two branches.
    Either(Vec<Self>, Vec<Self>),
    /// The end of the function.
    Unreachable,
}

/// A function with its contract.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Flow {
    /// The bounds that the function states.
    pub contract: Contract,
    /// Whether the contract lists the labels in reverse.
    pub is_reversed: bool,
    /// What the function does.
    pub steps: Vec<Step>,
}

/// How often each effect can have occurred, or [`None`] in unreachable code.
type Ranges = Option<[(usize, usize); LABELS]>;

impl Flow {
    /// Generates a flow.
    ///
    /// The contract is as narrow as possible. In half of the cases, one of its bounds is too narrow.
    #[must_use]
    pub fn draw(tc: &TestCase) -> Self {
        let steps = draw_steps(tc, 2);
        let unlimited = Contract([Bound::Unlimited; LABELS]);
        let walk = Walk::new(&unlimited, &steps);
        let ranges = walk.ranges.unwrap_or_default();
        let ranges: [_; LABELS] = std::array::from_fn(|label| (ranges[label].0, walk.peaks[label]));
        let mut bounds = ranges.map(|(least, greatest)| match number(tc, 5) {
            0 if greatest == 0 => Bound::Undeclared,
            1 => Bound::Unlimited,
            2 => Bound::AtLeast(least),
            _ if greatest == WITHOUT_LIMIT => Bound::AtLeast(least),
            3 => Bound::AtMost(greatest),
            _ if least == greatest => Bound::Exactly(least),
            _ => Bound::Between(least.min(greatest), greatest),
        });
        let label = number(tc, LABELS - 1);
        let (least, greatest) = ranges[label];
        match number(tc, 3) {
            0 if greatest == WITHOUT_LIMIT => bounds[label] = Bound::AtMost(number(tc, 120)),
            0 if greatest > 0 => bounds[label] = Bound::AtMost(greatest - 1),
            1 if least < WITHOUT_LIMIT => bounds[label] = Bound::AtLeast(least + 1),
            _ => {}
        }
        Self {
            contract: Contract(bounds),
            is_reversed: number(tc, 1) == 1,
            steps,
        }
    }

    /// Whether every range is within the bound of its label.
    #[must_use]
    pub fn is_allowed(&self) -> bool {
        let walk = Walk::new(&self.contract, &self.steps);
        let has_enough = |ranges: [(usize, usize); LABELS]| {
            let mut bounds = ranges.iter().zip(self.contract.0);
            bounds.all(|((least, _), bound)| bound.range().0 <= *least)
        };
        !walk.is_exceeded && walk.ranges.is_none_or(has_enough)
    }

    /// A function that compiles if the flow is allowed.
    #[must_use]
    pub fn render(&self, name: &str) -> String {
        let bounds = self.contract.0.iter().enumerate();
        let mut entries: Vec<_> = bounds
            .filter(|(_, bound)| **bound != Bound::Undeclared)
            .map(|(label, bound)| (label, *bound))
            .collect();
        if self.is_reversed {
            entries.reverse();
        }
        let mut text = format!(
            "pub fn {name}() {{\nlet s = start::<{}>();\n",
            list(&entries)
        );
        render_steps(&self.steps, false, &mut text);
        text + "can_end(&s);\n}\n"
    }
}

/// Follows the steps of a flow.
struct Walk<'a> {
    contract: &'a Contract,
    ranges: Ranges,
    /// The greatest numbers anywhere in the function.
    peaks: [usize; LABELS],
    /// Whether some effect exceeds its bound, or is not declared.
    is_exceeded: bool,
    is_in_loop: bool,
}

impl<'a> Walk<'a> {
    fn new(contract: &'a Contract, steps: &[Step]) -> Self {
        let mut walk = Self {
            contract,
            ranges: Some([(0, 0); LABELS]),
            peaks: [0; LABELS],
            is_exceeded: false,
            is_in_loop: false,
        };
        walk.follow(steps);
        walk
    }

    fn follow(&mut self, steps: &[Step]) {
        for step in steps {
            match step {
                Step::Once(grade) => self.charge(grade, false),
                Step::Loop(count, steps) => self.repeat(*count, steps),
                Step::Either(left, right) => {
                    let start = self.ranges;
                    self.follow(left);
                    let left = std::mem::replace(&mut self.ranges, start);
                    self.follow(right);
                    self.ranges = match (left, self.ranges) {
                        (Some(left), Some(right)) => Some(std::array::from_fn(|label| {
                            let (left, right) = (left[label], right[label]);
                            (left.0.min(right.0), left.1.max(right.1))
                        })),
                        (left, right) => left.or(right),
                    };
                }
                Step::Unreachable => self.ranges = None,
            }
        }
    }

    /// Follows as many iterations as can differ from each other.
    ///
    /// Each state must be allowed that some iteration can reach. The states of the first and the last
    /// iteration include all others. The contract has to list each effect of an iteration, unless the
    /// loop is unreachable and not within another one.
    fn repeat(&mut self, count: Option<usize>, steps: &[Step]) {
        if !self.is_in_loop && self.ranges.is_none() {
            return;
        }
        let unlimited = Contract(self.contract.0.map(|bound| match bound {
            Bound::Undeclared => bound,
            _ => Bound::Unlimited,
        }));
        let mut iteration = Walk::new(&unlimited, &[]);
        iteration.is_in_loop = true;
        iteration.follow(steps);
        self.is_exceeded |= iteration.is_exceeded;
        let iteration = iteration.ranges;
        let (Some(before), true) = (self.ranges, count != Some(0)) else {
            return;
        };
        let add = |least: usize, greatest: usize| {
            let iteration = iteration.unwrap_or_default();
            Some(std::array::from_fn(|label| {
                let ((min, max), (first, last)) = (before[label], iteration[label]);
                let min = min.saturating_add(multiply(least, first));
                (min, max.saturating_add(multiply_unlimited(greatest, last)))
            }))
        };
        let previous = count.map_or(WITHOUT_LIMIT, |count| count - 1);
        self.ranges = add(0, previous);
        let is_in_loop = std::mem::replace(&mut self.is_in_loop, true);
        self.follow(steps);
        self.is_in_loop = is_in_loop;
        self.ranges = match (iteration, count) {
            (None, Some(_)) => None,
            (_, Some(count)) => add(count, count),
            (_, None) => add(0, WITHOUT_LIMIT),
        };
    }

    fn charge(&mut self, grade: &Grade, is_optional: bool) {
        match grade {
            Grade::List(entries) => {
                let Some(ranges) = &mut self.ranges else {
                    return;
                };
                for (label, bound) in entries {
                    let (least, greatest) = bound.range();
                    let least = if is_optional { 0 } else { least };
                    let range = &mut ranges[*label];
                    range.0 = range.0.saturating_add(least);
                    range.1 = range.1.saturating_add(greatest);
                    self.peaks[*label] = self.peaks[*label].max(range.1);
                    let bound = self.contract.0[*label];
                    self.is_exceeded |= bound == Bound::Undeclared || range.1 > bound.range().1;
                }
            }
            Grade::Then(first, second) => {
                self.charge(first, is_optional);
                self.charge(second, is_optional);
            }
            Grade::Optional(grade) => self.charge(grade, true),
        }
    }
}

/// Generates the number of iterations of a loop.
fn iterations(tc: &TestCase) -> usize {
    match number(tc, 3) {
        0 | 1 => number(tc, 4),
        2 => number(tc, 120),
        _ => 10_usize.pow(u32::try_from(number(tc, 6)).unwrap_or_default()) - number(tc, 1),
    }
}

fn multiply(number: usize, value: usize) -> usize {
    match (number, value) {
        (0, _) => 0,
        (_, WITHOUT_LIMIT) => WITHOUT_LIMIT,
        _ => number * value,
    }
}

/// Like [`multiply`], but the first factor can also be no limit.
fn multiply_unlimited(number: usize, value: usize) -> usize {
    if number == WITHOUT_LIMIT {
        repeat(value)
    } else {
        multiply(number, value)
    }
}

fn repeat(number: usize) -> usize {
    if number == 0 { 0 } else { WITHOUT_LIMIT }
}

fn number(tc: &TestCase, greatest: usize) -> usize {
    tc.draw_silent(gs::integers::<usize>().min_value(0).max_value(greatest))
}

/// Generates a number whose digits are often 9 or 0, or no limit.
fn count(tc: &TestCase) -> usize {
    if number(tc, 7) == 7 {
        return WITHOUT_LIMIT;
    }
    let digits = 0..=number(tc, DIGITS - 1);
    digits.fold(0, |value, _| {
        let digit = match number(tc, 3) {
            0 => 0,
            1 => 9,
            _ => number(tc, 9),
        };
        value * 10 + digit
    })
}

fn draw_steps(tc: &TestCase, depth: u8) -> Vec<Step> {
    let length = number(tc, 3);
    let steps = (0..length).map(|_| match number(tc, if depth == 0 { 6 } else { 9 }) {
        0..=5 => Step::Once(draw_grade(tc, 2)),
        6 => Step::Unreachable,
        7 => Step::Either(draw_steps(tc, depth - 1), draw_steps(tc, depth - 1)),
        _ => {
            let count = (number(tc, 3) > 0).then(|| iterations(tc));
            Step::Loop(count, draw_steps(tc, depth - 1))
        }
    });
    steps.collect()
}

fn draw_grade(tc: &TestCase, depth: u8) -> Grade {
    let part = || Box::new(draw_grade(tc, depth - 1));
    match number(tc, if depth == 0 { 3 } else { 6 }) {
        0..=3 => {
            let length = number(tc, 2);
            let entries = (0..length).map(|_| (number(tc, LABELS - 1), draw_bound(tc)));
            Grade::List(entries.collect())
        }
        4 | 5 => Grade::Then(part(), part()),
        _ => Grade::Optional(part()),
    }
}

fn draw_bound(tc: &TestCase) -> Bound {
    let count = if number(tc, 3) == 3 { 120 } else { 3 };
    let count = number(tc, count);
    match number(tc, 9) {
        0..=4 => Bound::Exactly(count),
        5 | 6 => Bound::AtMost(count),
        7 => Bound::AtLeast(count),
        8 => Bound::Between(count, count + number(tc, 12)),
        _ => Bound::Unlimited,
    }
}

fn list(entries: &[(usize, Bound)]) -> String {
    entries
        .iter()
        .rev()
        .fold("()".to_owned(), |rest, (label, bound)| {
            let bound = match *bound {
                Bound::Undeclared => return rest,
                Bound::Exactly(number) => format!("Exactly<{}>", render(value(number))),
                Bound::AtMost(number) => format!("AtMost<{}>", render(value(number))),
                Bound::AtLeast(number) => format!("AtLeast<{}>", render(value(number))),
                Bound::Between(least, greatest) => {
                    format!(
                        "Between<{}, {}>",
                        render(value(least)),
                        render(value(greatest))
                    )
                }
                Bound::Unlimited => "Unlimited".to_owned(),
            };
            format!("(Occurs<{}, {bound}>, {rest})", LABEL_NAMES[*label])
        })
}

fn render_grade(grade: &Grade) -> String {
    match grade {
        Grade::List(entries) => list(entries),
        Grade::Then(first, second) => {
            format!("Then<{}, {}>", render_grade(first), render_grade(second))
        }
        Grade::Optional(grade) => format!("Optional<{}>", render_grade(grade)),
    }
}

/// Renders the steps of a loop without comparing their effects with the contract.
fn render_unchecked(steps: &[Step], text: &mut String) {
    let mut checked = String::new();
    render_steps(steps, true, &mut checked);
    let lines = checked
        .lines()
        .filter(|line| !line.starts_with("within_budget"));
    text.extend(lines.flat_map(|line| [line, "\n"]));
}

fn render_steps(steps: &[Step], is_in_loop: bool, text: &mut String) {
    for step in steps {
        let _ = match step {
            Step::Once(grade) => {
                let grade = render_grade(grade);
                writeln!(
                    text,
                    "let g = Slot::<{grade}>::NEW;\nlet s = after(&s, &g);\nwithin_budget(&s, &g);",
                )
            }
            Step::Loop(count, steps) => {
                let count = match count {
                    None => "UNKNOWN".to_owned(),
                    Some(0) => "Slot::<Never>::NEW".to_owned(),
                    Some(count) => format!("Slot::<Again<{}>>::NEW", render(value(count - 1))),
                };
                if !is_in_loop {
                    text.push_str("let f = fresh(&s);\n");
                }
                let _ = writeln!(text, "let n = {count};\nlet i = {{\nlet s = f;");
                render_unchecked(steps, text);
                text.push_str("s\n};\nlet b = s;\nlet s = within(&b, &i, &n);\n{\n");
                render_steps(steps, true, text);
                writeln!(text, "}}\nlet s = completed(&b, &i, &n);")
            }
            Step::Either(left, right) => {
                text.push_str("let l = {\n");
                render_steps(left, is_in_loop, text);
                text.push_str("s\n};\nlet r = {\n");
                render_steps(right, is_in_loop, text);
                writeln!(text, "s\n}};\nlet s = either(&l, &r);")
            }
            Step::Unreachable => writeln!(text, "let s = unreachable();"),
        };
    }
}
