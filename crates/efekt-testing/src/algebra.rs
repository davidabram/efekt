//! Terms and flows of grades, and what they mean.
//!
//! A [`Term`] uses the arithmetic with types in `efekt`, and a [`Flow`] the functions that
//! `#[effect]` calls. Both are compared with intervals of ordinary numbers.

use std::fmt::Write as _;

use hegel::{TestCase, generators as gs};

use crate::contract::{Bound, Contract, Notation};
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

/// A label with its bounds for a success and for an error.
pub type Entry = (usize, [Bound; 2]);

/// The effects of an operation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Grade {
    /// A list of labels with their bounds for a success and for an error.
    List(Vec<Entry>),
    /// A label, and another grade of the same operation as the rest of the list. Only a grade that is
    /// written by hand looks like this.
    Before(Entry, Box<Self>),
    /// One after the other.
    Then(Box<Self>, Box<Self>),
    /// Once or not at all.
    Optional(Box<Self>),
    /// The second one follows if the first one succeeds.
    AndThen(Box<Self>, Box<Self>),
    /// The second one follows if the first one fails.
    OrElse(Box<Self>, Box<Self>),
}

impl Grade {
    /// Generates a grade. Only some grades depend on the outcome of the operation.
    #[must_use]
    pub fn draw(tc: &TestCase, kind: Kind, depth: u8) -> Self {
        let part = || Box::new(Self::draw(tc, kind, depth - 1));
        let choice = match (kind, depth) {
            (_, 0) => 3,
            (Kind::Flat, _) => 7,
            (Kind::ByOutcome, _) => 11,
        };
        let entry = || {
            let label = number(tc, LABELS - 1);
            let bound = draw_bound(tc);
            let is_same = kind == Kind::Flat || number(tc, 1) == 0;
            (label, [bound, if is_same { bound } else { draw_bound(tc) }])
        };
        match number(tc, choice) {
            0..=3 => {
                let length = number(tc, 2);
                Self::List((0..length).map(|_| entry()).collect())
            }
            4 | 5 => Self::Then(part(), part()),
            6 => Self::Optional(part()),
            7 => Self::Before(entry(), part()),
            8 | 9 => Self::AndThen(part(), part()),
            _ => Self::OrElse(part(), part()),
        }
    }

    /// The type of the grade.
    #[must_use]
    pub fn render(&self) -> String {
        let pair = |name: &str, first: &Self, second: &Self| {
            format!("{name}<{}, {}>", first.render(), second.render())
        };
        match self {
            Self::List(entries) => list(entries),
            Self::Before(entry, rest) => format!("({}, {})", occurs(entry), rest.render()),
            Self::Then(first, second) => match &**second {
                Self::Optional(second) => pair("ThenOptional", first, second),
                second => pair("Then", first, second),
            },
            Self::Optional(grade) => format!("Optional<{}>", grade.render()),
            Self::AndThen(first, second) => pair("AndThen", first, second),
            Self::OrElse(first, second) => pair("OrElse", first, second),
        }
    }

    /// The labels in this grade, even if they never occur.
    fn labels(&self) -> Vec<usize> {
        match self {
            Self::List(entries) => entries.iter().map(|(label, _)| *label).collect(),
            Self::Before((label, _), rest) => [vec![*label], rest.labels()].concat(),
            Self::Optional(grade) => grade.labels(),
            Self::Then(first, second)
            | Self::AndThen(first, second)
            | Self::OrElse(first, second) => [first.labels(), second.labels()].concat(),
        }
    }

    /// The ranges after an operation with this grade, whatever its outcome is.
    ///
    /// If a list contains a label twice, the outcomes of each entry are joined before both are added.
    /// This is less exact than necessary, but only another name for the label makes it possible.
    #[must_use]
    pub fn follow_once(&self, start: Ranges) -> Ranges {
        let once = |grade: &Self, start| {
            let [success, failure] = grade.follow(start);
            join(success, failure)
        };
        match self {
            Self::List(entries) => entries
                .iter()
                .fold(start, |start, entry| once(&Self::List(vec![*entry]), start)),
            Self::Before(entry, rest) => rest.follow_once(once(&Self::List(vec![*entry]), start)),
            grade => once(grade, start),
        }
    }

    /// The ranges after an operation with this grade that succeeds, and after one that fails.
    #[must_use]
    pub fn follow(&self, start: Ranges) -> [Ranges; 2] {
        match self {
            Self::List(entries) => [0, 1].map(|outcome| {
                let mut ranges = start?;
                for (label, bounds) in entries {
                    let (least, greatest) = bounds[outcome].range();
                    let range = &mut ranges[*label];
                    range.0 = range.0.saturating_add(least);
                    range.1 = range.1.saturating_add(greatest);
                }
                Some(ranges)
            }),
            Self::Before(entry, rest) => [0, 1].map(|outcome| {
                let ranges = Self::List(vec![*entry]).follow(start)[outcome];
                rest.follow(ranges)[outcome]
            }),
            Self::Then(first, second) => [second.follow_once(first.follow_once(start)); 2],
            Self::Optional(grade) => [join(start, grade.follow_once(start)); 2],
            Self::AndThen(first, second) => {
                let [first, early] = first.follow(start);
                let [success, late] = second.follow(first);
                [success, join(early, late)]
            }
            Self::OrElse(first, second) => {
                let [early, first] = first.follow(start);
                let [late, failure] = second.follow(first);
                [join(early, late), failure]
            }
        }
    }
}

/// Whether grades and contracts make a difference between the outcomes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// None of them does.
    Flat,
    /// Some of them do.
    ByOutcome,
}

/// A part of a function.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// An operation.
    Once(Grade),
    /// An operation whose outcome decides which steps follow.
    Decide(Grade, Vec<Self>, Vec<Self>),
    /// A `for` that completes this number of iterations, or an unknown one.
    Loop(Option<usize>, Vec<Self>),
    /// Two branches.
    Either(Vec<Self>, Vec<Self>),
    /// A place where the function can return a value, an error, or either.
    CanEnd(Option<bool>),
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
pub type Ranges = Option<[(usize, usize); LABELS]>;

/// The ranges that include both.
fn join(left: Ranges, right: Ranges) -> Ranges {
    match (left, right) {
        (Some(left), Some(right)) => Some(std::array::from_fn(|label| {
            let (left, right) = (left[label], right[label]);
            (left.0.min(right.0), left.1.max(right.1))
        })),
        (left, right) => left.or(right),
    }
}

/// Whether every range is within its bound.
fn is_within(ranges: Ranges, bounds: &[Bound; LABELS]) -> bool {
    ranges.is_none_or(|ranges| {
        ranges.iter().zip(bounds).all(|((least, greatest), bound)| {
            let (min, max) = bound.range();
            min <= *least && *greatest <= max
        })
    })
}

/// Generates bounds that are as narrow as possible for these ranges.
fn draw_narrow(tc: &TestCase, ranges: [(usize, usize); LABELS]) -> [Bound; LABELS] {
    ranges.map(|(least, greatest)| match number(tc, 5) {
        0 if greatest == 0 => Bound::Undeclared,
        1 => Bound::Unlimited,
        2 => Bound::AtLeast(least),
        _ if greatest == WITHOUT_LIMIT => Bound::AtLeast(least),
        3 => Bound::AtMost(greatest),
        _ if least == greatest => Bound::Exactly(least),
        _ => Bound::Between(least.min(greatest), greatest),
    })
}

/// Makes one of the bounds too narrow, in half of the cases.
fn spoil(tc: &TestCase, ranges: [(usize, usize); LABELS], bounds: &mut [Bound; LABELS]) {
    let label = number(tc, LABELS - 1);
    let (least, greatest) = ranges[label];
    match number(tc, 3) {
        0 if greatest == WITHOUT_LIMIT => bounds[label] = Bound::AtMost(number(tc, 120)),
        0 if greatest > 0 => bounds[label] = Bound::AtMost(greatest - 1),
        1 if least < WITHOUT_LIMIT => bounds[label] = Bound::AtLeast(least + 1),
        _ => {}
    }
}

/// Generates a contract that is as narrow as possible for a success and for an error.
///
/// In half of the cases, one of its bounds is too narrow.
fn draw_contract(tc: &TestCase, ranges: [[(usize, usize); LABELS]; 2]) -> Contract {
    let [mut success, mut failure] = ranges.map(|ranges| draw_narrow(tc, ranges));
    if number(tc, 1) == 0 {
        spoil(tc, ranges[0], &mut success);
    } else {
        spoil(tc, ranges[1], &mut failure);
    }
    Contract {
        success,
        failure,
        notation: Notation::Split,
    }
}

/// The list of labels that a contract stands for.
fn declare(contract: &Contract, is_reversed: bool) -> String {
    let entries = contract.success.iter().zip(&contract.failure).enumerate();
    let entries = entries.filter(|(_, bounds)| *bounds != (&Bound::Undeclared, &Bound::Undeclared));
    let mut entries: Vec<_> = entries
        .map(|(label, (success, failure))| (label, [*success, *failure]))
        .collect();
    if is_reversed {
        entries.reverse();
    }
    list(&entries)
}

impl Flow {
    /// Generates a flow.
    ///
    /// The contract is as narrow as possible. In half of the cases, one of its bounds is too narrow.
    #[must_use]
    pub fn draw(tc: &TestCase, kind: Kind) -> Self {
        let steps = draw_steps(tc, kind, 2);
        let unlimited = Contract::flat([Bound::Unlimited; LABELS]);
        let walk = Walk::new(&unlimited, &steps);
        let contract = match kind {
            Kind::Flat => {
                let ranges = walk.ranges.unwrap_or_default();
                let ranges = std::array::from_fn(|label| (ranges[label].0, walk.peaks[label]));
                let mut bounds = draw_narrow(tc, ranges);
                spoil(tc, ranges, &mut bounds);
                Contract::flat(bounds)
            }
            Kind::ByOutcome => {
                let mut ranges = walk
                    .exits
                    .map(|exit| join(exit, walk.ranges).unwrap_or_default());
                let peak = number(tc, 1);
                for (range, greatest) in ranges[peak].iter_mut().zip(walk.peaks) {
                    range.1 = greatest;
                }
                draw_contract(tc, ranges)
            }
        };
        Self {
            contract,
            is_reversed: number(tc, 1) == 1,
            steps,
        }
    }

    /// Whether every range is within the bound of its label.
    #[must_use]
    pub fn is_allowed(&self) -> bool {
        let mut walk = Walk::new(&self.contract, &self.steps);
        walk.follow(&[Step::CanEnd(None)]);
        !walk.is_exceeded
    }

    /// A function that compiles if the flow is allowed.
    #[must_use]
    pub fn render(&self, name: &str) -> String {
        let contract = declare(&self.contract, self.is_reversed);
        let mut text = format!("pub fn {name}() {{\nlet s = start::<{contract}>();\n");
        let is_flat = self.contract.notation == Notation::Flat;
        render_steps(&self.steps, false, &mut text);
        text + if is_flat {
            "can_end(&s);\n}\n"
        } else {
            "can_succeed(&s);\ncan_fail(&s);\n}\n"
        }
    }
}

/// An effect with a grade, and a contract that it might satisfy.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Weakening {
    /// What the effect does.
    pub grade: Grade,
    /// What someone claims about it.
    pub contract: Contract,
}

impl Weakening {
    /// Generates a grade, and a contract for it that is too narrow in half of the cases.
    #[must_use]
    pub fn draw(tc: &TestCase) -> Self {
        let grade = Grade::draw(tc, Kind::ByOutcome, 2);
        let ranges = grade.follow(Some([(0, 0); LABELS]));
        let contract = if number(tc, 2) == 0 {
            let ranges = join(ranges[0], ranges[1]).unwrap_or_default();
            let mut bounds = draw_narrow(tc, ranges);
            spoil(tc, ranges, &mut bounds);
            Contract::flat(bounds)
        } else {
            draw_contract(tc, ranges.map(Option::unwrap_or_default))
        };
        Self { grade, contract }
    }

    /// Whether the contract allows everything that the effect does.
    #[must_use]
    pub fn is_allowed(&self) -> bool {
        let Self { grade, contract } = self;
        let [success, failure] = grade.follow(Some([(0, 0); LABELS]));
        let mut labels = grade.labels().into_iter();
        labels.all(|label| is_declared(contract, label))
            && is_within(success, &contract.success)
            && is_within(failure, &contract.failure)
    }

    /// A function that compiles if the contract allows the grade.
    #[must_use]
    pub fn render(&self, name: &str) -> String {
        format!(
            "pub fn {name}(effect: Effect<impl Computation<(), Output = (), Error = (), \
             Grade = {}>>) {{\nlet _ = effect.check_grade::<(), {}, _>();\n}}\n",
            self.grade.render(),
            declare(&self.contract, false),
        )
    }
}

/// Whether the contract lists a label, for any outcome.
fn is_declared(contract: &Contract, label: usize) -> bool {
    [contract.success[label], contract.failure[label]] != [Bound::Undeclared; 2]
}

/// Follows the steps of a flow.
struct Walk<'a> {
    contract: &'a Contract,
    ranges: Ranges,
    /// The ranges wherever the function can return a value, and wherever it can return an error.
    exits: [Ranges; 2],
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
            exits: [None; 2],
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
                Step::Once(grade) => {
                    let ranges = grade.follow_once(self.ranges);
                    self.charge(grade, ranges);
                    self.ranges = ranges;
                }
                Step::Decide(grade, then, otherwise) => {
                    let outcomes = grade.follow(self.ranges);
                    for ranges in outcomes {
                        self.charge(grade, ranges);
                    }
                    self.either(outcomes, [then, otherwise]);
                }
                Step::Loop(count, steps) => self.repeat(*count, steps),
                Step::Either(left, right) => self.either([self.ranges; 2], [left, right]),
                Step::CanEnd(outcome) => {
                    let bounds = [self.contract.success, self.contract.failure];
                    for (index, bounds) in bounds.iter().enumerate() {
                        if *outcome != Some(index == 1) {
                            self.exits[index] = join(self.exits[index], self.ranges);
                            self.is_exceeded |= !is_within(self.ranges, bounds);
                        }
                    }
                }
                Step::Unreachable => self.ranges = None,
            }
        }
    }

    fn either(&mut self, starts: [Ranges; 2], branches: [&[Step]; 2]) {
        let ends = [0, 1].map(|index| {
            self.ranges = starts[index];
            self.follow(branches[index]);
            self.ranges
        });
        self.ranges = join(ends[0], ends[1]);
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
        let unlimited = Contract::flat(std::array::from_fn(|label| {
            if is_declared(self.contract, label) {
                Bound::Unlimited
            } else {
                Bound::Undeclared
            }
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

    /// Compares the ranges after an operation with the contract.
    fn charge(&mut self, grade: &Grade, ranges: Ranges) {
        let Some(ranges) = ranges else { return };
        let mut labels = grade.labels().into_iter();
        self.is_exceeded |= labels.any(|label| !is_declared(self.contract, label));
        let limits = ranges
            .iter()
            .zip(self.contract.limits())
            .zip(&mut self.peaks);
        for (((_, greatest), limit), peak) in limits {
            *peak = (*peak).max(*greatest);
            self.is_exceeded |= *greatest > limit;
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

fn draw_steps(tc: &TestCase, kind: Kind, depth: u8) -> Vec<Step> {
    let length = number(tc, 3);
    let part = || draw_steps(tc, kind, depth - 1);
    let choice = match (kind, depth) {
        (_, 0) => 6,
        (Kind::Flat, _) => 9,
        (Kind::ByOutcome, _) => 15,
    };
    let steps = (0..length).map(|_| match number(tc, choice) {
        0..=5 => Step::Once(Grade::draw(tc, kind, 2)),
        6 => Step::Unreachable,
        7 => Step::Either(part(), part()),
        8 | 9 => {
            let count = (number(tc, 3) > 0).then(|| iterations(tc));
            Step::Loop(count, part())
        }
        10 => Step::CanEnd([None, Some(true), Some(false)][number(tc, 2)]),
        _ => {
            let grade = Grade::draw(tc, kind, 2);
            let [mut then, mut otherwise] = [part(), part()];
            match number(tc, 5) {
                0 | 1 => otherwise = vec![Step::CanEnd(Some(false)), Step::Unreachable],
                2 => then.extend([Step::CanEnd(Some(true)), Step::Unreachable]),
                _ => {}
            }
            Step::Decide(grade, then, otherwise)
        }
    });
    steps.collect()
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

fn list(entries: &[Entry]) -> String {
    let entries = entries.iter().rev();
    entries.fold("()".to_owned(), |rest, entry| {
        format!("({}, {rest})", occurs(entry))
    })
}

fn occurs((label, [success, failure]): &Entry) -> String {
    let bound = if success == failure {
        render_bound(*success)
    } else {
        let [success, failure] = [success, failure].map(|bound| render_bound(*bound));
        format!("OnOutcome<{success}, {failure}>")
    };
    format!("Occurs<{}, {bound}>", LABEL_NAMES[*label])
}

fn render_bound(bound: Bound) -> String {
    let render = |number| render(value(number));
    match bound {
        Bound::Undeclared => render_bound(Bound::Exactly(0)),
        Bound::Exactly(number) => format!("Exactly<{}>", render(number)),
        Bound::AtMost(number) => format!("AtMost<{}>", render(number)),
        Bound::AtLeast(number) => format!("AtLeast<{}>", render(number)),
        Bound::Between(least, greatest) => {
            format!("Between<{}, {}>", render(least), render(greatest))
        }
        Bound::Unlimited => "Unlimited".to_owned(),
    }
}

/// Renders the steps of a loop without comparing their effects with the contract.
fn render_unchecked(steps: &[Step], text: &mut String) {
    let mut checked = String::new();
    render_steps(steps, true, &mut checked);
    let is_check = |line: &str| line.starts_with("within_budget") || line.starts_with("can_");
    let lines = checked.lines().filter(|line| !is_check(line));
    text.extend(lines.flat_map(|line| [line, "\n"]));
}

fn render_steps(steps: &[Step], is_in_loop: bool, text: &mut String) {
    for step in steps {
        let _ = match step {
            Step::Once(grade) => {
                let grade = grade.render();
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
                let _ = writeln!(text, "let k = {count};\nlet i = {{\nlet s = f;");
                render_unchecked(steps, text);
                text.push_str("s\n};\nlet b = s;\nlet s = within(&b, &i, &k);\n{\n");
                render_steps(steps, true, text);
                writeln!(text, "}}\nlet s = completed(&b, &i, &k);")
            }
            Step::Either(left, right) => {
                text.push_str("let l = {\n");
                render_steps(left, is_in_loop, text);
                text.push_str("s\n};\nlet r = {\n");
                render_steps(right, is_in_loop, text);
                writeln!(text, "s\n}};\nlet s = either(&l, &r);")
            }
            Step::Decide(grade, then, otherwise) => {
                let grade = grade.render();
                let _ = writeln!(
                    text,
                    "let g = Slot::<{grade}>::NEW;\nlet (y, n) = outcomes(&s, &g);\n\
                     within_budget(&y, &g);\nwithin_budget(&n, &g);\nlet l = {{\nlet s = y;",
                );
                render_steps(then, is_in_loop, text);
                text.push_str("s\n};\nlet r = {\nlet s = n;\n");
                render_steps(otherwise, is_in_loop, text);
                writeln!(text, "s\n}};\nlet s = either(&l, &r);")
            }
            Step::CanEnd(outcome) => {
                let functions: &[_] = match outcome {
                    Some(true) => &["can_succeed"],
                    Some(false) => &["can_fail"],
                    None => &["can_succeed", "can_fail"],
                };
                text.extend(functions.iter().map(|name| format!("{name}(&s);\n")));
                Ok(())
            }
            Step::Unreachable => writeln!(text, "let s = unreachable();"),
        };
    }
}
