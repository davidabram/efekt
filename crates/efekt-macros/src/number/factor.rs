//! What each element of a slice counts.

use proc_macro2::{Span, TokenStream};
use quote::quote_spanned;

use super::digits;

/// What the elements of a slice count, one after the other.
///
/// `items.len().min(10)` is 1 for the first 10 elements and 0 for the others. There is only one way to write each
/// list: no piece is empty, and two pieces next to each other are different.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Factor {
    /// Numbers of elements, and what each of these counts.
    pieces: Vec<(u64, u64)>,
    /// What each element after them counts.
    rest: u64,
}

impl Factor {
    pub const ZERO: Self = Self::every(0);

    /// The length itself.
    pub const ONCE: Self = Self::every(1);

    /// The same number for every element.
    const fn every(rest: u64) -> Self {
        Self {
            pieces: Vec::new(),
            rest,
        }
    }

    /// A length that is at most `length`.
    pub fn first(length: u64) -> Self {
        Self::ONCE.limit(length)
    }

    /// Adds a piece at the end.
    fn push(&mut self, count: u64, each: u64) {
        if count == 0 {
            return;
        }
        match self.pieces.last_mut() {
            Some((last, other)) if *other == each && last.checked_add(count).is_some() => {
                *last += count;
            }
            _ => self.pieces.push((count, each)),
        }
    }

    /// Says what all other elements count.
    fn end(mut self, rest: u64) -> Self {
        while self.pieces.pop_if(|(_, each)| *each == rest).is_some() {}
        self.rest = rest;
        self
    }

    /// Calculates with what each element counts in both lists.
    fn zip(&self, other: &Self, calculate: impl Fn(u64, u64) -> Option<u64>) -> Option<Self> {
        let mut result = Self::ZERO;
        let (mut left, mut right) = (self.pieces.iter().copied(), other.pieces.iter().copied());
        let (mut first, mut second) = (left.next(), right.next());
        loop {
            let count = match (first, second) {
                (None, None) => break,
                (Some((count, _)), None) | (None, Some((count, _))) => count,
                (Some((count, _)), Some((other, _))) => count.min(other),
            };
            let advance =
                |piece: &mut Option<(u64, u64)>, rest: u64, next: &mut dyn Iterator<Item = _>| {
                    let Some((length, each)) = *piece else {
                        return rest;
                    };
                    *piece = if length == count {
                        next.next()
                    } else {
                        Some((length - count, each))
                    };
                    each
                };
            let each = [
                advance(&mut first, self.rest, &mut left),
                advance(&mut second, other.rest, &mut right),
            ];
            result.push(count, calculate(each[0], each[1])?);
        }
        Some(result.end(calculate(self.rest, other.rest)?))
    }

    pub fn add(&self, other: &Self) -> Option<Self> {
        self.zip(other, u64::checked_add)
    }

    pub fn multiply(&self, number: u64) -> Option<Self> {
        self.zip(&Self::ZERO, |each, _| each.checked_mul(number))
    }

    /// The same list, as long as the sum is at most `number`.
    pub fn limit(&self, number: u64) -> Self {
        let mut result = Self::ZERO;
        let mut remaining = number;
        for (count, each) in self.pieces.iter().copied().chain([(u64::MAX, self.rest)]) {
            let fitting = remaining
                .checked_div(each)
                .map_or(count, |most| most.min(count));
            result.push(fitting, each);
            remaining -= fitting * each;
            if fitting < count {
                result.push(u64::from(remaining > 0), remaining);
                break;
            }
        }
        result.end(0)
    }

    /// The same list without the first elements, as long as their sum is at most `number`.
    pub fn reduce(&self, number: u64) -> Self {
        let mut result = Self::ZERO;
        let mut remaining = number;
        for (count, each) in self.pieces.iter().copied().chain([(u64::MAX, self.rest)]) {
            let gone = remaining
                .checked_div(each)
                .map_or(count, |most| most.min(count));
            result.push(gone, 0);
            remaining -= gone * each;
            if gone < count {
                let is_divided = remaining > 0;
                result.push(u64::from(is_divided), each - remaining);
                result.push(count - gone - u64::from(is_divided), each);
                remaining = 0;
            }
        }
        result.end(self.rest)
    }

    /// The sum of the first `length` elements, and the list after them.
    pub fn cut(&self, length: u64) -> Option<(u64, Self)> {
        let mut rest = Self::ZERO;
        let (mut sum, mut remaining) = (0_u64, length);
        for (count, each) in self.pieces.iter().copied() {
            let gone = remaining.min(count);
            sum = sum.checked_add(gone.checked_mul(each)?)?;
            remaining -= gone;
            rest.push(count - gone, each);
        }
        let sum = sum.checked_add(remaining.checked_mul(self.rest)?)?;
        Some((sum, rest.end(self.rest)))
    }

    /// What the elements of another list count that are there. Each of these counts once, and they come first.
    pub fn follow(&self, others: &Self) -> Self {
        let result = self.zip(others, |each, is_there| {
            (is_there <= 1).then_some(each * is_there)
        });
        result.unwrap_or_else(|| self.clone())
    }

    /// By how much the sum can be greater than that of another list, if there is a limit.
    pub fn excess(&self, other: &Self) -> Option<u128> {
        if self.rest > other.rest {
            return None;
        }
        let difference = |list: &Self, length| Some(u128::from(list.cut(length)?.0));
        let mut ends = Vec::new();
        for list in [self, other] {
            let mut end = 0_u64;
            for (count, _) in &list.pieces {
                end = end.checked_add(*count)?;
                ends.push(end);
            }
        }
        ends.into_iter().try_fold(0, |greatest: u128, end| {
            let excess = difference(self, end)?.saturating_sub(difference(other, end)?);
            Some(greatest.max(excess))
        })
    }

    pub fn is_zero(&self) -> bool {
        *self == Self::ZERO
    }

    /// Whether each element counts once or never.
    pub fn is_simple(&self) -> bool {
        self.rest <= 1 && self.pieces.iter().all(|(_, each)| *each <= 1)
    }

    /// Returns the list as a type.
    pub fn to_type(&self, span: Span) -> TokenStream {
        let rest = digits(self.rest, span);
        self.pieces.iter().rfold(rest, |rest, (count, each)| {
            let (count, each) = (digits(*count, span), digits(*each, span));
            quote_spanned!(span=> ::efekt::grade::First<#count, #each, #rest>)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The sum of the first elements, by looking at each of them.
    fn sum(factor: &Factor, length: u64) -> u64 {
        let mut elements = Vec::new();
        for (count, each) in &factor.pieces {
            elements.extend((0..*count).map(|_| *each));
        }
        (0..length)
            .map(|index| {
                let element = elements.get(usize::try_from(index).unwrap());
                element.copied().unwrap_or(factor.rest)
            })
            .sum()
    }

    fn lists() -> Vec<Factor> {
        let mut lists = vec![Factor::ZERO, Factor::ONCE, Factor::every(3)];
        for first in [1, 2, 5] {
            for (each, rest) in [(0, 1), (1, 0), (2, 0), (3, 1), (0, 2)] {
                let mut list = Factor::ZERO;
                list.push(first, each);
                lists.push(list.clone().end(rest));
                list.push(3, each + 1);
                lists.push(list.end(rest));
            }
        }
        lists
    }

    fn is_normal(factor: &Factor) -> bool {
        let each = factor.pieces.iter().map(|(_, each)| *each);
        let each: Vec<_> = each.chain([factor.rest]).collect();
        factor.pieces.iter().all(|(count, _)| *count > 0)
            && each.windows(2).all(|pair| pair[0] != pair[1])
    }

    #[test]
    fn calculations_with_elements_are_those_with_sums() {
        for list in lists() {
            assert!(is_normal(&list));
            for number in 0..14 {
                let (limited, reduced) = (list.limit(number), list.reduce(number));
                let (before, after) = list.cut(number).unwrap();
                let first = list.follow(&Factor::first(number));
                assert!(
                    [&limited, &reduced, &after, &first]
                        .into_iter()
                        .all(is_normal)
                );
                assert_eq!(before, sum(&list, number));
                for length in 0..30 {
                    let value = sum(&list, length);
                    assert_eq!(sum(&limited, length), value.min(number));
                    assert_eq!(sum(&reduced, length), value.saturating_sub(number));
                    assert_eq!(before + sum(&after, length), sum(&list, number + length));
                    assert_eq!(sum(&first, length), sum(&list, length.min(number)));
                }
            }
            for other in lists() {
                let both = list.add(&other).unwrap();
                assert!(is_normal(&both));
                let lengths = 0..40;
                let excess = lengths.map(|length| {
                    let (left, right) = (sum(&list, length), sum(&other, length));
                    assert_eq!(sum(&both, length), left + right);
                    left.saturating_sub(right)
                });
                let greatest = excess.max().unwrap();
                match list.excess(&other) {
                    Some(excess) => assert_eq!(excess, greatest.into(), "{list:?} {other:?}"),
                    None => assert!(list.rest > other.rest),
                }
            }
        }
    }

    #[test]
    fn large_numbers_are_no_problem() {
        let once = Factor::ONCE;
        assert_eq!(once.limit(u64::MAX).pieces, [(u64::MAX, 1)]);
        assert_eq!(once.reduce(u64::MAX).pieces, [(u64::MAX, 0)]);
        assert_eq!(Factor::every(2).cut(u64::MAX), None);
        assert_eq!(Factor::every(u64::MAX).limit(5).pieces, [(1, 5)]);
        assert_eq!(Factor::every(u64::MAX).multiply(2), None);
    }
}
