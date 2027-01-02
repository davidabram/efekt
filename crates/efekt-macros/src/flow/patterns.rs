//! Finds out which lengths a pattern matches.
//!
//! A pattern such as `[first, ..]` or `2..=4` says something about a length if it matches, and sometimes also if it
//! does not. The two are different questions: `[0, ..]` only matches slices with an element, but a slice that it
//! does not match can have one as well. So [`Matched`] has a set of lengths for each of them.

use syn::{Expr, Ident, Pat, PatGuard, PatIdent, PatRange, RangeLimits};

use super::bindings::Fact;
use super::outcomes::matches_all;
use super::slices::{Measured, Size, literal};
use super::steps::Condition;

/// A set of lengths, as intervals in ascending order with others between them.
///
/// An interval has a least and a greatest length. Without a greatest one, it has no limit.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Lengths(Vec<(u64, Option<u64>)>);

impl Lengths {
    pub fn from(least: u64) -> Self {
        Self(vec![(least, None)])
    }

    pub fn all() -> Self {
        Self::from(0)
    }

    /// The lengths up to the greatest one, which has to be less than the maximum of its type.
    fn between(least: u64, greatest: u64) -> Self {
        if least <= greatest {
            Self(vec![(least, Some(greatest))])
        } else {
            Self::default()
        }
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The lengths that are not in another set.
    pub fn without(&self, other: &Self) -> Self {
        let mut intervals = self.0.clone();
        for (least, greatest) in &other.0 {
            let parts = intervals.into_iter().flat_map(|(first, last)| {
                let before = least.checked_sub(1).map(|end| {
                    let end = last.map_or(end, |last| last.min(end));
                    (first, Some(end))
                });
                let after = greatest.map(|greatest| (first.max(greatest + 1), last));
                let is_proper =
                    |(first, last): &(u64, Option<u64>)| last.is_none_or(|last| *first <= last);
                before.into_iter().chain(after).filter(is_proper)
            });
            intervals = parts.collect();
        }
        Self(intervals)
    }

    fn with(&self, other: &Self) -> Self {
        let all = Self::all();
        all.without(&all.without(self).without(other))
    }

    /// Whether a slice or a part of one has such a length.
    pub fn condition(&self, size: Size) -> Condition {
        let conditions = self.0.iter().map(|(least, greatest)| {
            let is_less =
                greatest.map(|greatest| Condition::Not(Box::new(size.reaches(greatest + 1))));
            match (*least, is_less) {
                (0, None) => Condition::Known(true),
                (0, Some(is_less)) => is_less,
                (least, None) => size.reaches(least),
                (least, Some(is_less)) => {
                    Condition::And(Box::new(size.reaches(least)), Box::new(is_less))
                }
            }
        });
        let any = |left, right| Condition::Or(Box::new(left), Box::new(right));
        conditions.reduce(any).unwrap_or(Condition::Known(false))
    }
}

/// A value about whose length a pattern says something.
pub enum Subject {
    /// A reference to a slice or an array.
    List(Measured),
    /// A length itself.
    Length(Measured),
}

/// What a pattern says about a length.
pub struct Matched<'a> {
    /// The lengths for which the pattern can match.
    pub possible: Lengths,
    /// The lengths for which it matches, whatever the elements are.
    pub certain: Lengths,
    /// Names that have to be variables for that. A constant with the same name only matches some values.
    pub variables: Vec<&'a Ident>,
    /// The greatest literal that the result relies on, even if it is not a limit of the lengths.
    pub literal: u64,
}

impl Matched<'_> {
    fn exactly(lengths: Lengths) -> Self {
        Self {
            certain: lengths.clone(),
            possible: lengths,
            variables: Vec::new(),
            literal: 0,
        }
    }

    /// A pattern about which nothing is known.
    fn unknown() -> Self {
        Self {
            certain: Lengths::default(),
            ..Self::exactly(Lengths::all())
        }
    }

    /// Whether the pattern says nothing about the length.
    pub fn is_unknown(&self) -> bool {
        self.possible == Lengths::all() && self.certain.is_empty()
    }

    /// Whether the pattern matches every value.
    pub fn is_complete(&self) -> bool {
        self.certain == Lengths::all()
    }

    /// Whether the pattern matches a value of this size. That remains open if the elements decide.
    pub fn condition(&self, size: Size) -> Condition {
        let possible = self.possible.condition(size);
        let unknown = self.possible.without(&self.certain);
        if unknown.is_empty() {
            return possible;
        }
        let is_matched = Condition::And(
            Box::new(unknown.condition(size)),
            Box::new(Condition::unknown()),
        );
        if self.certain.is_empty() {
            return is_matched;
        }
        Condition::Or(Box::new(self.certain.condition(size)), Box::new(is_matched))
    }
}

impl Subject {
    pub const fn measured(&self) -> &Measured {
        let (Self::List(measured) | Self::Length(measured)) = self;
        measured
    }

    /// Finds out what a pattern for this value says about its length.
    pub fn matched<'a>(&self, pattern: &'a Pat) -> Matched<'a> {
        match pattern {
            Pat::Guard(PatGuard { pat, .. }) => Matched {
                certain: Lengths::default(),
                ..self.matched(pat)
            },
            Pat::Ident(PatIdent {
                subpat: Some((_, pattern)),
                ..
            }) => self.matched(pattern),
            Pat::Ident(_) => {
                let mut variables = Vec::new();
                if matches_all(pattern, &mut variables) {
                    Matched {
                        variables,
                        ..Matched::exactly(Lengths::all())
                    }
                } else {
                    Matched::unknown()
                }
            }
            Pat::Or(alternatives) => {
                let nothing = Matched::exactly(Lengths::default());
                let cases = alternatives.cases.iter().map(|case| self.matched(case));
                cases.fold(nothing, |mut all, case| {
                    all.possible = all.possible.with(&case.possible);
                    all.certain = all.certain.with(&case.certain);
                    all.variables.extend(case.variables);
                    all.literal = all.literal.max(case.literal);
                    all
                })
            }
            Pat::Paren(pattern) => self.matched(&pattern.pat),
            Pat::Wild(_) => Matched::exactly(Lengths::all()),
            _ => {
                let matched = match self {
                    Self::List(_) => matched_list(pattern),
                    Self::Length(_) => matched_length(pattern),
                };
                matched.unwrap_or_else(Matched::unknown)
            }
        }
    }

    /// The names that a pattern gives to this value and to the elements between others, and what is known about
    /// them if it matches.
    pub fn named(&self, pattern: &Pat) -> Vec<(Ident, Fact)> {
        match (self, pattern) {
            (_, Pat::Guard(PatGuard { pat, .. })) => self.named(pat),
            (_, Pat::Paren(pattern)) => self.named(&pattern.pat),
            (_, Pat::Ident(name)) => {
                let fact = match self {
                    Self::List(list) => Fact::List(list.size, list.form),
                    Self::Length(length) => Fact::Length(length.size),
                };
                let mut named = match &name.subpat {
                    Some((_, pattern)) => self.named(pattern),
                    None => Vec::new(),
                };
                named.extend(constant(name).map(|name| (name.clone(), fact)));
                named
            }
            (Self::List(list), Pat::Slice(slice)) => {
                let rest = slice.elems.iter().find(|element| is_rest(element));
                let others = slice.elems.len().saturating_sub(1) as u64;
                let Some(Pat::Ident(name)) = rest else {
                    return Vec::new();
                };
                let named = constant(name).zip(list.size.without(others));
                let named = named.map(|(name, size)| (name.clone(), Fact::List(size, list.form)));
                named.into_iter().collect()
            }
            _ => Vec::new(),
        }
    }
}

/// The name in a pattern, if it stands for the value itself and nothing can change the variable.
fn constant(pattern: &PatIdent) -> Option<&Ident> {
    let is_constant = pattern.by_ref.is_none() && pattern.mutability.is_none();
    is_constant.then_some(&pattern.ident)
}

/// Whether an element of a slice pattern stands for any number of elements: `..` or `name @ ..`.
fn is_rest(element: &Pat) -> bool {
    match element {
        Pat::Ident(PatIdent {
            subpat: Some((_, pattern)),
            ..
        }) => matches!(**pattern, Pat::Rest(_)),
        _ => matches!(element, Pat::Rest(_)),
    }
}

/// Whether an element of a slice pattern could stand for any number of elements, because only the compiler knows what
/// a macro in it expands to.
fn is_open(element: &Pat) -> bool {
    match element {
        Pat::Ident(PatIdent {
            subpat: Some((_, pattern)),
            ..
        }) => is_open(pattern),
        _ => matches!(element, Pat::Macro(_) | Pat::Verbatim(_)),
    }
}

/// Finds out how long a slice has to be for a pattern such as `[first, .., last]`.
///
/// A pattern has at most one `..`. So a macro can only expand to that if there is no other one.
fn matched_list(pattern: &Pat) -> Option<Matched<'_>> {
    let slice = match pattern {
        Pat::Reference(pattern) => return matched_list(&pattern.pat),
        Pat::Slice(slice) => slice,
        _ => return None,
    };
    let (rest, elements): (Vec<_>, Vec<_>) = slice.elems.iter().partition(|part| is_rest(part));
    let length = elements.len() as u64;
    let lengths = if !rest.is_empty() {
        Lengths::from(length)
    } else if elements.iter().any(|element| is_open(element)) {
        Lengths::from(length - 1)
    } else {
        Lengths::between(length, length)
    };
    let mut variables = Vec::new();
    let is_certain = elements
        .into_iter()
        .all(|element| matches_all(element, &mut variables));
    let certain = if is_certain {
        lengths.clone()
    } else {
        variables.clear();
        Lengths::default()
    };
    Some(Matched {
        possible: lengths,
        certain,
        variables,
        literal: 0,
    })
}

/// Finds out which lengths are in a pattern such as `3` or `1..=4`.
fn matched_length(pattern: &Pat) -> Option<Matched<'_>> {
    let (lengths, literal) = match pattern {
        Pat::Lit(number) => {
            let number = literal(&Expr::Lit(number.clone()))?;
            (Lengths::between(number, number), number)
        }
        Pat::Range(PatRange {
            attrs,
            start,
            limits,
            end,
        }) if attrs.is_empty() => {
            let limit = |limit: &Option<Box<Expr>>| limit.as_deref().map(literal);
            let least = match limit(start) {
                Some(start) => start?,
                None => 0,
            };
            let end = match limit(end) {
                Some(end) => Some(end?),
                None => None,
            };
            let lengths = match (end, limits) {
                (None, _) => Lengths::from(least),
                (Some(end), RangeLimits::Closed(_)) => Lengths::between(least, end),
                (Some(end), RangeLimits::HalfOpen(_)) => match end.checked_sub(1) {
                    Some(greatest) => Lengths::between(least, greatest),
                    None => Lengths::default(),
                },
            };
            (lengths, end.unwrap_or_default().max(least))
        }
        _ => return None,
    };
    Some(Matched {
        literal,
        ..Matched::exactly(lengths)
    })
}

#[cfg(test)]
mod tests {
    use syn::ext::IdentExt;
    use syn::parse_quote;

    use super::*;
    use crate::flow::Form;

    /// Whether a length is in a set, without any of the functions that combine sets.
    fn contains(lengths: &Lengths, length: u64) -> bool {
        let mut intervals = lengths.0.iter();
        intervals.any(|(least, greatest)| {
            *least <= length && greatest.is_none_or(|greatest| length <= greatest)
        })
    }

    #[test]
    fn sets_contain_what_their_parts_contain() {
        let sets = [
            Lengths::default(),
            Lengths::all(),
            Lengths::from(3),
            Lengths::between(0, 0),
            Lengths::between(2, 4),
            Lengths::between(0, 1).with(&Lengths::between(3, 3)),
            Lengths::between(1, 2).with(&Lengths::from(5)),
        ];
        for left in &sets {
            for right in &sets {
                for length in 0..9 {
                    let [first, second] = [left, right].map(|set| contains(set, length));
                    assert_eq!(contains(&left.with(right), length), first || second);
                    assert_eq!(contains(&left.without(right), length), first && !second);
                }
            }
        }
    }

    fn pattern(tokens: &proc_macro2::TokenStream) -> Pat {
        let arm: syn::Arm = parse_quote!(#tokens => {});
        arm.pat
    }

    fn subject(is_list: bool) -> Subject {
        let measured = Measured {
            size: Size::Slice {
                slice: 0,
                skipped: 0,
            },
            form: Form::Slice,
            companion: None,
        };
        if is_list {
            Subject::List(measured)
        } else {
            Subject::Length(measured)
        }
    }

    macro_rules! zero {
        () => {
            0
        };
    }

    macro_rules! rest {
        () => {
            ..
        };
    }

    /// Compares what a pattern says with what it does for slices whose elements are all 0 or all 1.
    #[test]
    fn patterns_match_what_they_say() {
        macro_rules! check {
            ($is_list:literal, $list:ident => $value:expr; $($pattern:pat),* $(,)?) => {
                $({
                    let pattern = pattern(&quote::quote!($pattern));
                    let matched = subject($is_list).matched(&pattern);
                    assert!(!matched.is_unknown());
                    for length in 0..8_usize {
                        let matches = [0, 1].map(|element| {
                            let elements = vec![element; length];
                            let $list = &elements[..];
                            #[allow(unused, clippy::all, clippy::pedantic)]
                            match $value { $pattern => true, _ => false }
                        });
                        let [possible, certain] = [&matched.possible, &matched.certain]
                            .map(|set| contains(set, length as u64));
                        assert!(possible || !matches.contains(&true), "{length}");
                        assert!(!certain || !matches.contains(&false), "{length}");
                    }
                })*
            };
        }
        check!(true, list => list;
            [], [_], [_, _], [first, ..], [.., last], [first, rest @ ..], [rest @ .., last],
            [a, rest @ .., b], [..], [0, rest @ ..], [0], [] | [_], [] | [0, ..], [_] | [0, _, ..],
            &[], &[_, ..], whole @ [_, ..], all, _,
            [zero!(), _], [zero!(), ..], [_, rest!()], [rest!(), zero!()], [_, others @ rest!()],
        );
        check!(false, list => list.len();
            0, 1, 0 | 1, 0..=3, 2..5, 3.., (..2), (..=2), 1 | 4.., few @ 1..=2, other, _,
        );
    }

    /// With `overflowing_literals`, each of them can be another number on a target with fewer bits.
    #[test]
    fn no_literal_is_forgotten() {
        for (tokens, literal) in [
            (quote::quote!(7), 7),
            (quote::quote!(3..=7), 7),
            (quote::quote!(3..7), 7),
            (quote::quote!(7..), 7),
            (quote::quote!(7..=3), 7),
            (quote::quote!(0..=7 | 2..), 7),
            (quote::quote!(few @ (1 | 7) if is_allowed), 7),
            (quote::quote!(_), 0),
        ] {
            let pattern = pattern(&tokens);
            assert_eq!(
                subject(false).matched(&pattern).literal,
                literal,
                "{tokens}"
            );
        }
    }

    #[test]
    fn elements_that_can_differ_leave_the_length_open() {
        for (is_list, tokens) in [
            (true, quote::quote!([0, ..])),
            (true, quote::quote!([Some(_), rest @ ..])),
            (true, quote::quote!([LIMIT, ..])),
            (true, quote::quote!([first, ..] if first.enabled)),
            (true, quote::quote!(LIST)),
            (true, quote::quote!(pattern!())),
            (false, quote::quote!(LIMIT)),
            (false, quote::quote!(limits::MAX)),
            (false, quote::quote!(0 if is_allowed)),
            (false, quote::quote!(0..LIMIT)),
            (false, quote::quote!(1_000_000_000_000_000_000)),
        ] {
            let pattern = pattern(&tokens);
            assert!(subject(is_list).matched(&pattern).certain.is_empty());
        }
    }

    #[test]
    fn the_elements_between_others_have_a_name() {
        let named = |tokens| {
            let named = subject(true).named(&pattern(&tokens)).into_iter();
            let named = named.map(|(name, fact)| (name.unraw().to_string(), fact));
            named.collect::<Vec<_>>()
        };
        let part = |name: &str, skipped| {
            let fact = Fact::List(Size::Slice { slice: 0, skipped }, Form::Slice);
            (name.to_owned(), fact)
        };
        assert_eq!(named(quote::quote!([_, rest @ ..])), [part("rest", 1)]);
        assert_eq!(named(quote::quote!([a, rest @ .., b])), [part("rest", 2)]);
        assert_eq!(named(quote::quote!([rest @ ..])), [part("rest", 0)]);
        assert_eq!(named(quote::quote!(all)), [part("all", 0)]);
        assert_eq!(
            named(quote::quote!(all @ [_, rest @ ..])),
            [part("rest", 1), part("all", 0)]
        );
        for tokens in [
            quote::quote!([_, ..]),
            quote::quote!([_, rest]),
            quote::quote!([_, mut rest @ ..]),
            quote::quote!([_, ref rest @ ..]),
            quote::quote!(&[_, ref rest @ ..]),
            quote::quote!([_, rest @ ..] | [rest @ ..]),
        ] {
            assert_eq!(named(tokens), []);
        }
    }
}
