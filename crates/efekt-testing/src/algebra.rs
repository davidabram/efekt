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
}

impl Term {
    /// Generates a term.
    #[must_use]
    pub fn draw(tc: &TestCase, depth: u8) -> Self {
        let choice = if depth == 0 { 0 } else { number(tc, 6) };
        let part = || Box::new(Self::draw(tc, depth - 1));
        match choice {
            0 | 1 => Self::Number(count(tc)),
            2 | 3 => Self::Sum(part(), part()),
            4 => Self::Min(part(), part()),
            5 => Self::Max(part(), part()),
            _ => Self::Repeat(part()),
        }
    }

    /// The value according to ordinary arithmetic.
    #[must_use]
    pub fn value(&self) -> usize {
        match self {
            Self::Number(number) => *number,
            Self::Sum(left, right) => left.value().saturating_add(right.value()),
            Self::Min(left, right) => left.value().min(right.value()),
            Self::Max(left, right) => left.value().max(right.value()),
            Self::Repeat(term) => repeat(term.value()),
        }
    }

    /// The type of the term.
    #[must_use]
    pub fn render(&self) -> String {
        match self {
            Self::Number(number) => self::render(*number),
            Self::Sum(left, right) => format!("Sum<{}, {}>", left.render(), right.render()),
            Self::Min(left, right) => format!("Min<{}, {}>", left.render(), right.render()),
            Self::Max(left, right) => format!("Max<{}, {}>", left.render(), right.render()),
            Self::Repeat(term) => format!("<{} as Repeat>::Output", term.render()),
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
    match number(tc, 7) {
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

/// The type of a number. The digits are in reverse, as `Times<2, Times<1>>` for 12.
#[must_use]
pub fn render(number: usize) -> String {
    if number == WITHOUT_LIMIT {
        return "WithoutLimit".to_owned();
    }
    let tens = match number / 10 {
        0 => String::new(),
        tens => format!(", {}", render(tens)),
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
    /// An operation in a loop.
    Repeated(Grade),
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
        render_steps(&self.steps, &mut text);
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
}

impl<'a> Walk<'a> {
    fn new(contract: &'a Contract, steps: &[Step]) -> Self {
        let mut walk = Self {
            contract,
            ranges: Some([(0, 0); LABELS]),
            peaks: [0; LABELS],
            is_exceeded: false,
        };
        walk.follow(steps);
        walk
    }

    fn follow(&mut self, steps: &[Step]) {
        for step in steps {
            match step {
                Step::Once(grade) => self.charge(grade, false, false),
                Step::Repeated(grade) => self.charge(grade, true, true),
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

    fn charge(&mut self, grade: &Grade, is_optional: bool, is_repeated: bool) {
        match grade {
            Grade::List(entries) => {
                let Some(ranges) = &mut self.ranges else {
                    return;
                };
                for (label, bound) in entries {
                    let (least, greatest) = bound.range();
                    let least = if is_optional { 0 } else { least };
                    let greatest = if is_repeated {
                        repeat(greatest)
                    } else {
                        greatest
                    };
                    let range = &mut ranges[*label];
                    range.0 = range.0.saturating_add(least);
                    range.1 = range.1.saturating_add(greatest);
                    self.peaks[*label] = self.peaks[*label].max(range.1);
                    let bound = self.contract.0[*label];
                    self.is_exceeded |= bound == Bound::Undeclared || range.1 > bound.range().1;
                }
            }
            Grade::Then(first, second) => {
                self.charge(first, is_optional, is_repeated);
                self.charge(second, is_optional, is_repeated);
            }
            Grade::Optional(grade) => self.charge(grade, true, is_repeated),
        }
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
        0..=3 => Step::Once(draw_grade(tc, 2)),
        4 | 5 => Step::Repeated(draw_grade(tc, 2)),
        6 => Step::Unreachable,
        _ => Step::Either(draw_steps(tc, depth - 1), draw_steps(tc, depth - 1)),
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
                Bound::Exactly(number) => format!("Exactly<{}>", render(number)),
                Bound::AtMost(number) => format!("AtMost<{}>", render(number)),
                Bound::AtLeast(number) => format!("AtLeast<{}>", render(number)),
                Bound::Between(least, greatest) => {
                    format!("Between<{}, {}>", render(least), render(greatest))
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

fn render_steps(steps: &[Step], text: &mut String) {
    for step in steps {
        let _ = match step {
            Step::Once(grade) | Step::Repeated(grade) => {
                let function = match step {
                    Step::Once(_) => "after",
                    _ => "repeated",
                };
                writeln!(
                    text,
                    "let g = Slot::<{}>::NEW;\nlet s = {function}(&s, &g);\nwithin_budget(&s, &g);",
                    render_grade(grade),
                )
            }
            Step::Either(left, right) => {
                text.push_str("let l = {\n");
                render_steps(left, text);
                text.push_str("s\n};\nlet r = {\n");
                render_steps(right, text);
                writeln!(text, "s\n}};\nlet s = either(&l, &r);")
            }
            Step::Unreachable => writeln!(text, "let s = unreachable();"),
        };
    }
}
