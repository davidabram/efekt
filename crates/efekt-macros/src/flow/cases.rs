//! What a function does for different lengths of its slices.
//!
//! The length of a parameter never changes while the function runs. So whatever a condition such as
//! `items.is_empty()` says about it is a property of the arguments, and not of a place in the function. That makes
//! it unnecessary to carry facts along every path: the function is described once for each [`Case`] of the lengths.
//! Together, the cases contain every length. In each of them, all these conditions have a known result, so the
//! branches that are impossible in this case are left out.
//!
//! In the case in which a slice has at least 2 elements, its length is `2 + n`, where `n` can be any number again.
//! So the numbers of a case need no conditions either, and a part without the first element has the length `1 + n`.
//! Nothing is ever subtracted from a length that could be smaller: where that would happen, the function has
//! panicked before, and its description ends there.

use std::collections::{BTreeMap, BTreeSet};

use proc_macro2::{Ident, Span, TokenStream};
use quote::{ToTokens, format_ident, quote};

use super::slices::Size;
use super::steps::{Condition, Head, Jump, Kind, Loop, Steps};
use crate::grade::Grade;
use crate::number::{self, Number};
use crate::symbols::Symbols;

/// The lengths for which the function behaves differently than for the next smaller one, for each slice.
pub type Cuts = BTreeMap<usize, BTreeSet<u64>>;

/// Finds everything in a function that depends on whether a slice has enough elements.
pub fn cuts(steps: &Steps) -> Cuts {
    let mut cuts = Cuts::new();
    collect(steps, &mut cuts);
    cuts
}

fn collect(steps: &Steps, cuts: &mut Cuts) {
    for step in steps {
        let mut add = |slice: usize, length: u64| {
            if length > 0 {
                cuts.entry(slice).or_default().insert(length);
            }
        };
        match &step.kind {
            Kind::Require { slice, length } => add(*slice, *length),
            Kind::If(condition, ..)
            | Kind::Select(condition, _)
            | Kind::Loop(Loop {
                head: Head::While(condition),
                ..
            }) => condition.for_each_length(&mut add),
            Kind::Loop(iteration) => {
                if let Head::For {
                    size: Some(Size::Slice { slice, skipped }),
                    ..
                } = iteration.head
                    && Departures::contain(iteration)
                {
                    add(slice, skipped.saturating_add(1));
                }
            }
            _ => {}
        }
        for part in step.kind.parts() {
            collect(part, cuts);
        }
    }
}

/// Finds operations after which the loop around them never goes on.
///
/// Such an operation happens once at most, but only if there is an element. Without the case of an empty slice, it
/// would seem to happen once for any length. All other operations count for each element anyway, so most loops
/// need no cases.
struct Departures {
    /// Whether another iteration can follow a `break` and a `continue` for each scope.
    scopes: BTreeMap<usize, [bool; 2]>,
    is_found: bool,
}

impl Departures {
    fn contain(iteration: &Loop) -> bool {
        let mut departures = Self {
            scopes: BTreeMap::from([(iteration.scope, [false, true])]),
            is_found: false,
        };
        departures.steps(&iteration.body, true);
        departures.is_found
    }

    /// Whether another iteration can follow these steps, if one can follow after them.
    fn steps(&mut self, steps: &Steps, mut next: bool) -> bool {
        for step in steps.iter().rev() {
            let is_possible = self.kind(&step.kind, next);
            next = is_possible || next && !step.conditions.is_empty();
        }
        next
    }

    /// Whether another iteration can follow one of these branches.
    fn any<'a>(&mut self, branches: impl Iterator<Item = &'a Steps>, next: bool) -> bool {
        let branches: Vec<_> = branches.map(|steps| self.steps(steps, next)).collect();
        branches.contains(&true)
    }

    fn operation(&mut self, next: bool) -> bool {
        self.is_found |= !next;
        next
    }

    fn kind(&mut self, kind: &Kind, next: bool) -> bool {
        match kind {
            Kind::Perform { .. } | Kind::Store { .. } => self.operation(next),
            Kind::CanEnd(..)
            | Kind::Require { .. }
            | Kind::Learn(..)
            | Kind::Copy { .. }
            | Kind::Forget(_) => next,
            Kind::Diverge => false,
            Kind::Jump(Jump {
                scopes,
                is_continue,
                ..
            }) => {
                let mut targets = scopes.iter().filter_map(|scope| self.scopes.get(scope));
                next || targets.any(|next| next[usize::from(*is_continue)])
            }
            Kind::Aside(steps) => {
                self.steps(steps, false);
                next
            }
            Kind::Either(branches) => {
                let steps = branches.iter().map(|branch| &branch.steps);
                self.any(steps, next)
            }
            Kind::AnyOrder(left, right) => {
                let next = self.steps(left, next);
                self.steps(right, next)
            }
            Kind::If(condition, then, otherwise) => {
                let then = self.steps(then, next);
                let otherwise = self.steps(otherwise, next);
                self.condition(condition, then, otherwise)
            }
            Kind::Select(condition, branches) => {
                let steps = branches.iter().map(|(_, branch)| &branch.steps);
                let next = self.any(steps, next);
                self.condition(condition, next, next)
            }
            Kind::Block { scope, steps } => {
                self.scopes.insert(*scope, [next; 2]);
                self.steps(steps, next)
            }
            Kind::Loop(Loop {
                scope, head, body, ..
            }) => {
                self.scopes.insert(*scope, [next; 2]);
                let mut again = self.steps(body, next);
                if let Head::While(condition) = head {
                    again = self.condition(condition, again, next);
                }
                again || next
            }
        }
    }

    fn condition(&mut self, condition: &Condition, yes: bool, no: bool) -> bool {
        match condition {
            Condition::Evaluate(steps) => self.steps(steps, yes || no),
            Condition::Known(is_true) => {
                if *is_true {
                    yes
                } else {
                    no
                }
            }
            Condition::Not(condition) => self.condition(condition, no, yes),
            Condition::And(left, right) => {
                let right = self.condition(right, yes, no);
                self.condition(left, right, no)
            }
            Condition::Or(left, right) => {
                let right = self.condition(right, yes, no);
                self.condition(left, yes, right)
            }
            Condition::After(steps, condition) => {
                let next = self.condition(condition, yes, no);
                self.steps(steps, next)
            }
            Condition::Succeeds { .. } => self.operation(yes || no),
            Condition::Stored { .. } | Condition::Reaches { .. } => yes || no,
            Condition::Outcome {
                success,
                failure,
                steps,
            } => {
                self.scopes.insert(*success, [yes; 2]);
                self.scopes.insert(*failure, [no; 2]);
                self.steps(steps, false)
            }
            Condition::Matches(condition, _) => self.condition(condition, yes || no, yes || no),
        }
    }
}

/// The lengths that a slice has in a case. Without a greatest one, they have no limit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Interval {
    least: u64,
    greatest: Option<u64>,
}

/// The lengths that the slices have.
#[derive(Clone)]
pub struct Case(Vec<Interval>);

/// The greatest number of cases that are described.
const CASES: usize = 12;

/// How many lengths get a case of their own, if a function treats all of them the same. More of them are a single
/// case, in which the numbers have to be right for all greater lengths as well.
const WIDTH: u64 = 4;

impl Interval {
    const ANY: Self = Self {
        least: 0,
        greatest: None,
    };

    /// Divides all lengths at the cuts.
    fn between(cuts: &BTreeSet<u64>, width: u64) -> Vec<Self> {
        let mut intervals = Vec::new();
        let mut least = 0;
        for next in cuts.iter().copied() {
            let lengths = if next - least <= width {
                least..next
            } else {
                0..0
            };
            if lengths.is_empty() {
                intervals.push(Self {
                    least,
                    greatest: Some(next - 1),
                });
            }
            intervals.extend(lengths.map(|length| Self {
                least: length,
                greatest: Some(length),
            }));
            least = next;
        }
        intervals.push(Self {
            least,
            greatest: None,
        });
        intervals
    }

    fn is_single(self) -> bool {
        self.greatest == Some(self.least)
    }

    /// Whether the slice has at least this number of elements, if that is the same for all of these lengths.
    fn reaches(self, length: u64) -> Option<bool> {
        if self.least >= length {
            return Some(true);
        }
        let is_less = self.greatest.is_some_and(|greatest| greatest < length);
        is_less.then_some(false)
    }
}

impl Case {
    /// Divides all lengths of some slices into cases in which a function never has to ask for a length.
    ///
    /// If there would be too many, some of the slices are not divided. Then both results of such a question are
    /// possible.
    pub fn all(cuts: &Cuts, count: usize) -> Vec<Self> {
        let none = BTreeSet::new();
        let divide = |width| {
            let slices = (0..count).map(|slice| cuts.get(&slice).unwrap_or(&none));
            slices.map(|cuts| Interval::between(cuts, width)).collect()
        };
        let product = |intervals: &Vec<Vec<Interval>>| {
            let counts = intervals.iter().map(Vec::len);
            counts.fold(1, usize::saturating_mul)
        };
        let mut intervals: Vec<Vec<_>> = divide(WIDTH);
        if product(&intervals) > CASES {
            intervals = divide(1);
        }
        while product(&intervals) > CASES
            && let Some(longest) = intervals.iter_mut().max_by_key(|intervals| intervals.len())
        {
            *longest = vec![Interval::ANY];
        }
        let first = vec![Self(Vec::new())];
        intervals.iter().fold(first, |cases, intervals| {
            let extended = cases.iter().flat_map(|Self(case)| {
                intervals.iter().map(|interval| {
                    let mut case = case.clone();
                    case.push(*interval);
                    Self(case)
                })
            });
            extended.collect()
        })
    }

    /// The case that contains all lengths.
    pub fn any(count: usize) -> Self {
        Self(vec![Interval::ANY; count])
    }

    pub fn reaches(&self, slice: usize, length: u64) -> Option<bool> {
        self.0[slice].reaches(length)
    }

    /// The types for the lengths that are not known in this case.
    ///
    /// Their names appear in messages, and say which case is meant: `items_len_is_0` or `items_len_minus_1`.
    fn symbols(&self, symbols: &Symbols) -> Vec<(Ident, TokenStream)> {
        let names = self
            .names(symbols)
            .into_iter()
            .map(ToTokens::into_token_stream);
        symbols.names().cloned().zip(names).collect()
    }

    /// The names of these types.
    pub fn names(&self, symbols: &Symbols) -> Vec<Ident> {
        let intervals = self.0.iter();
        let symbols = symbols.names().zip(intervals).map(|(name, interval)| {
            let symbol = crate::symbols::symbol(name);
            let Interval { least, .. } = interval;
            if interval.is_single() {
                format_ident!("{symbol}_is_{least}")
            } else if *least > 0 {
                format_ident!("{symbol}_minus_{least}")
            } else {
                symbol
            }
        });
        symbols.collect()
    }

    /// The contract with the numbers that it has in this case, or nothing if one of them is too large.
    pub fn contract(&self, contract: &Grade, symbols: &Symbols) -> Option<TokenStream> {
        let names: Vec<_> = symbols.names().collect();
        let assume = |number: &Number| {
            number.assume(&|parameter| {
                let slice = names
                    .iter()
                    .position(|name| number::is_same(name, parameter));
                let interval = slice.map_or(Interval::ANY, |slice| self.0[slice]);
                (interval.least, !interval.is_single())
            })
        };
        let contract = contract.with_numbers(&assume)?;
        Some(contract.to_type(&self.symbols(symbols)))
    }

    /// The number of elements that are certain in this case, and the slice that can have any number in addition.
    ///
    /// Returns nothing if nobody knows whether the slice is long enough for the length to exist.
    fn number(&self, size: Size) -> Option<(u64, Option<usize>)> {
        match size {
            Size::Slice { slice, skipped } => {
                let interval = self.0[slice];
                let constant = interval.least.checked_sub(skipped)?;
                Some((constant, (!interval.is_single()).then_some(slice)))
            }
            Size::Constant(length) => Some((length, None)),
        }
    }

    /// The length of a slice as an argument of a function.
    pub fn argument(&self, size: Option<Size>, symbols: &Symbols) -> TokenStream {
        let Some((constant, slice)) = size.and_then(|size| self.number(size)) else {
            return quote!(::efekt::__private::Unmeasured);
        };
        let number = self.sum(constant, slice, symbols);
        quote!(::efekt::__private::Exact<#number>)
    }

    /// How often a loop over a slice runs its body, or nothing if it never does.
    pub fn iterations(&self, size: Size, symbols: &Symbols) -> Option<TokenStream> {
        let digits = |number| number::digits(number, Span::call_site());
        let count = match self.number(size) {
            None => return Some(quote!(::efekt::__private::UNKNOWN)),
            Some((0, None)) => return None,
            Some((constant, None)) => {
                let repetitions = digits(constant - 1);
                quote!(::efekt::__private::Again<#repetitions>)
            }
            Some((0, Some(slice))) => {
                let terms = self.terms(slice, symbols);
                quote!(::efekt::__private::Elements<#terms>)
            }
            Some((constant, slice)) => {
                let repetitions = self.sum(constant - 1, slice, symbols);
                let number = self.sum(constant, slice, symbols);
                quote!(::efekt::__private::Nonempty<#repetitions, #number>)
            }
        };
        Some(quote!(::efekt::__private::iterations::<#count>()))
    }

    fn terms(&self, slice: usize, symbols: &Symbols) -> TokenStream {
        let name = symbols.names().nth(slice);
        let factor =
            |other: &Ident| u64::from(name.is_some_and(|name| number::is_same(name, other)));
        number::terms(&self.symbols(symbols), factor, Span::call_site())
    }

    fn sum(&self, constant: u64, slice: Option<usize>, symbols: &Symbols) -> TokenStream {
        let constant = number::digits(constant, Span::call_site());
        let Some(slice) = slice else { return constant };
        let terms = self.terms(slice, symbols);
        quote!(::efekt::grade::Linear<#constant, #terms>)
    }
}
