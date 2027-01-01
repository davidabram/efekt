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

use super::adapters::{self, Window};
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
                    window: Some(window),
                    ..
                } = &iteration.head
                {
                    window.for_each_length(Departures::contain(iteration), &mut add);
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

    /// How many elements are in a window, as a number that is certain in this case and a slice that can have any
    /// number in addition. The flag tells whether that is the number itself, and not only the greatest one.
    ///
    /// Returns nothing if nobody knows how many there are.
    fn visited(&self, window: &Window) -> Option<(u64, Option<usize>, bool)> {
        let limited = |length: u64| window.limit.map_or(length, |limit| limit.min(length));
        let (slice, skipped) = match window.size {
            None => return window.limit.map(|limit| (limit, None, false)),
            Some(Size::Constant(length)) => return Some((limited(length), None, true)),
            Some(Size::Slice { slice, skipped }) => (slice, skipped),
        };
        let interval = self.0[slice];
        let least = interval.least.saturating_sub(skipped);
        let greatest = interval
            .greatest
            .map(|length| length.saturating_sub(skipped));
        if greatest == Some(least) || window.limit.is_some_and(|limit| limit <= least) {
            return Some((limited(least), None, true));
        }
        let is_limited = window
            .limit
            .filter(|limit| greatest.is_none_or(|greatest| greatest > *limit));
        Some(match is_limited {
            Some(limit) => (limit, None, false),
            None if interval.least < skipped => (interval.least, Some(slice), false),
            None => (least, Some(slice), true),
        })
    }

    /// How often a loop runs its body, or nothing if it never does.
    pub fn iterations(&self, window: &Window, symbols: &Symbols) -> Option<TokenStream> {
        let (count, is_certain) = match self.visited(window) {
            None => return Some(quote!(::efekt::__private::UNKNOWN)),
            Some((constant, None, is_certain)) => (adapters::repetitions(constant)?, is_certain),
            Some((0, Some(slice), is_certain)) => {
                let terms = self.terms(slice, symbols);
                let count = quote!(::efekt::__private::Elements<#terms>);
                (count, is_certain)
            }
            Some((constant, slice, is_certain)) => {
                let repetitions = self.sum(constant - 1, slice, symbols);
                let number = self.sum(constant, slice, symbols);
                let count = quote!(::efekt::__private::Nonempty<#repetitions, #number>);
                (count, is_certain)
            }
        };
        let count = if is_certain && !window.is_partial {
            count
        } else {
            quote!(::efekt::__private::Partly<#count>)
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

#[cfg(test)]
mod tests {
    use super::*;

    fn cases(cuts: &[&[u64]]) -> Vec<Case> {
        let cuts = cuts.iter().map(|cuts| cuts.iter().copied().collect());
        let cuts: Vec<BTreeSet<_>> = cuts.collect();
        let count = cuts.len();
        Case::all(&cuts.into_iter().enumerate().collect(), count)
    }

    fn contains(case: &Case, lengths: &[u64]) -> bool {
        let intervals = case.0.iter().zip(lengths);
        intervals.into_iter().all(|(interval, length)| {
            let Interval { least, greatest } = interval;
            least <= length && greatest.is_none_or(|greatest| *length <= greatest)
        })
    }

    #[test]
    fn every_length_has_exactly_one_case() {
        let cuts: [&[&[u64]]; 7] = [
            &[&[]],
            &[&[1]],
            &[&[1, 2, 7]],
            &[&[5]],
            &[&[6, 20]],
            &[&[1, 3], &[], &[2]],
            &[&[1, 30, 60], &[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13]],
        ];
        for cuts in cuts {
            let cases = cases(cuts);
            assert!(cases.len() <= CASES, "{cuts:?}");
            for first in 0..70 {
                for second in 0..20 {
                    let lengths = [first, second, first % 5];
                    let found = cases
                        .iter()
                        .filter(|case| contains(case, &lengths[..cuts.len()]));
                    assert_eq!(found.count(), 1, "{lengths:?} with {cuts:?}");
                }
            }
        }
    }

    #[test]
    fn a_case_answers_every_question_unless_there_are_too_many() {
        let few: &[&[u64]] = &[&[1, 3, 20], &[1]];
        for case in cases(few) {
            for (slice, cuts) in few.iter().enumerate() {
                for cut in *cuts {
                    let length = case.0[slice].least;
                    assert_eq!(case.reaches(slice, *cut), Some(length >= *cut));
                }
            }
        }
        let many: Vec<u64> = (1..=CASES as u64).collect();
        let cases = cases(&[&many, &[1]]);
        assert_eq!(cases.len(), 2);
        assert_eq!(cases[0].reaches(0, 1), None);
        assert_eq!(cases[0].reaches(1, 1), Some(false));
        assert_eq!(cases[1].reaches(1, 1), Some(true));
    }

    /// Numbers that look random, but are the same in every run.
    struct Numbers(u64);

    impl Numbers {
        fn below(&mut self, limit: u64) -> u64 {
            self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let mixed = (self.0 ^ (self.0 >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            let mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            (mixed ^ (mixed >> 31)) % limit
        }

        fn cut(&mut self) -> u64 {
            match self.below(4) {
                0 => self.below(3),
                1 | 2 => self.below(3 * WIDTH),
                _ => [u64::MAX, u64::MAX - 1, 1 << 60][usize::try_from(self.below(3)).unwrap()],
            }
        }
    }

    /// Every length has a case, whatever the function asks for, and a case never claims anything wrong about it.
    #[test]
    fn a_case_is_right_for_each_of_its_lengths() {
        let mut numbers = Numbers(0);
        let (mut divided, mut undivided) = (0, 0);
        for _ in 0..3_000 {
            let cuts: Vec<Vec<u64>> = (0..=numbers.below(4))
                .map(|_| (0..numbers.below(6)).map(|_| numbers.cut()).collect())
                .collect();
            let positive = |cuts: &Vec<u64>| cuts.iter().copied().filter(|cut| *cut > 0).collect();
            let found: Cuts = cuts.iter().map(positive).enumerate().collect();
            let needed: usize = found.values().map(|cuts| cuts.len() + 1).product();
            let cases = Case::all(&found, cuts.len());
            assert!((1..=CASES).contains(&cases.len()), "{cuts:?}");
            for _ in 0..20 {
                let lengths = cuts.iter().map(|cuts| match cuts.as_slice() {
                    [] => numbers.cut(),
                    cuts => {
                        let cut = cuts[usize::try_from(numbers.below(cuts.len() as u64)).unwrap()];
                        cut.saturating_add(numbers.below(4)).saturating_sub(2)
                    }
                });
                let lengths: Vec<_> = lengths.collect();
                let mut found = cases.iter().filter(|case| contains(case, &lengths));
                let (Some(case), None) = (found.next(), found.next()) else {
                    panic!("{lengths:?} needs one case for {cuts:?}");
                };
                for (slice, (length, cuts)) in lengths.iter().zip(&cuts).enumerate() {
                    for cut in cuts {
                        match case.reaches(slice, *cut) {
                            Some(answer) => assert_eq!(answer, length >= cut, "{lengths:?}"),
                            None => assert!(needed > CASES, "{cuts:?} is not too much"),
                        }
                    }
                    let skipped = numbers.cut();
                    match case.number(Size::Slice { slice, skipped }) {
                        Some((constant, None)) => {
                            divided += 1;
                            assert_eq!(length.checked_sub(skipped), Some(constant));
                        }
                        Some((constant, Some(other))) => {
                            divided += 1;
                            assert_eq!(other, slice);
                            assert!(length.checked_sub(skipped) >= Some(constant));
                        }
                        None => undivided += 1,
                    }
                }
            }
        }
        assert!(divided > 1_000 && undivided > 1_000);
    }

    /// The number of elements in a window, without any case.
    fn count(window: &Window, length: u64) -> u64 {
        let Some(Size::Slice { skipped, .. }) = window.size else {
            unreachable!("the window belongs to a slice");
        };
        let count = length.saturating_sub(skipped);
        window.limit.map_or(count, |limit| count.min(limit))
    }

    /// A case never claims anything wrong about the number of elements in a window. If the cases divide the lengths
    /// for this window, it knows the number for each of them.
    #[test]
    fn a_case_is_right_for_the_elements_of_each_window() {
        let mut numbers = Numbers(1);
        let (mut divided, mut limits) = (0, 0);
        for _ in 0..20_000 {
            let window = Window {
                size: Some(Size::Slice {
                    slice: 0,
                    skipped: numbers.cut() % (1 << 61),
                }),
                limit: (numbers.below(4) > 0).then(|| numbers.cut()),
                is_partial: false,
            };
            let mut found = Cuts::new();
            let is_divided = numbers.below(2) == 0;
            if is_divided {
                window.for_each_length(numbers.below(2) == 0, &mut |slice, length| {
                    if length > 0 {
                        found.entry(slice).or_default().insert(length);
                    }
                });
            } else {
                found.insert(0, BTreeSet::from([numbers.cut().max(1)]));
            }
            let cases = Case::all(&found, 1);
            let mut lengths: Vec<u64> = found.values().flatten().copied().collect();
            lengths.push(numbers.cut());
            for length in lengths {
                let length = length.saturating_add(numbers.below(4)).saturating_sub(2);
                let case = cases.iter().find(|case| contains(case, &[length]));
                let case = case.expect("every length has a case");
                let count = count(&window, length);
                let Some((constant, slice, is_certain)) = case.visited(&window) else {
                    panic!("a window of a slice has a greatest number");
                };
                let others = slice.map_or(0, |_| length - case.0[0].least);
                if is_certain {
                    assert_eq!(count, constant + others, "{window:?} for {length}");
                    divided += 1;
                } else {
                    assert!(
                        count <= constant.saturating_add(others),
                        "{window:?} for {length}"
                    );
                    assert!(!is_divided, "{window:?} is not certain for {length}");
                    limits += 1;
                }
            }
        }
        assert!(divided > 1_000 && limits > 1_000);
    }

    #[test]
    fn a_part_has_no_length_where_it_might_not_exist() {
        let cases = cases(&[&[2]]);
        let number = |case: &Case, skipped| case.number(Size::Slice { slice: 0, skipped });
        let numbers: Vec<_> = cases.iter().map(|case| number(case, 2)).collect();
        assert_eq!(numbers, [None, None, Some((0, Some(0)))]);
        let numbers: Vec<_> = cases.iter().map(|case| number(case, 1)).collect();
        assert_eq!(numbers, [None, Some((0, None)), Some((1, Some(0)))]);
    }
}
