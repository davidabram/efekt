//! What is known about stored results at a place in a function.
//!
//! A result can be created long before something depends on its outcome. Until then, the effects of its
//! operation are not part of the current state. They are in a pair of states of their own, one for each
//! outcome. What the function has done so far is the sum of the current state and one side of each
//! pair:
//!
//! ```text
//! state + (success1 or failure1) + (success2 or failure2)
//! ```
//!
//! Whoever learns an outcome knows the side of the pair. Nobody has to list the combinations of several
//! outcomes, because each pair is independent of the others.
//!
//! Several results can have the same outcome, for example if one is a copy of another, and the effects
//! that depend on an outcome can be in several pairs. So results and pairs refer to a number that stands
//! for their common outcome. A result can also have the opposite of an outcome. An outcome never changes. What is known about it at one place is still
//! true wherever the function continues from there.

use std::collections::{BTreeMap, BTreeSet};

use proc_macro2::{Ident, TokenStream};
use quote::{ToTokens, quote};

use super::description::{state, variable};

/// How the outcome of a result depends on the one with this number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Link {
    pub outcome: usize,
    /// Whether the result is a success if the other outcome is an error.
    pub is_inverted: bool,
}

/// What a place knows about the outcome of a result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    /// Whether the result is a success.
    Known(bool),
    Unknown(Link),
}

impl Link {
    pub const fn new(outcome: usize) -> Self {
        Self {
            outcome,
            is_inverted: false,
        }
    }
}

impl View {
    /// The same for a result with the opposite outcome.
    pub const fn inverted(self) -> Self {
        match self {
            Self::Known(is_success) => Self::Known(!is_success),
            Self::Unknown(Link {
                outcome,
                is_inverted,
            }) => Self::Unknown(Link {
                outcome,
                is_inverted: !is_inverted,
            }),
        }
    }
}

/// Two outcomes that are never what the flags say at the same time. The first one has the smaller number.
pub type Conflict = [(usize, bool); 2];

/// What is known where the function continues.
#[derive(Clone, Debug, Default)]
pub struct Situation {
    /// The outcome of each stored result, unless nothing distinguishes a success from an error.
    pub results: BTreeMap<usize, Link>,
    /// The outcomes that are known.
    pub known: BTreeMap<usize, bool>,
    /// Outcomes that exclude each other.
    pub conflicts: BTreeSet<Conflict>,
    /// The pairs whose effects are not part of the current state, with the outcome that decides.
    pub pairs: BTreeMap<usize, usize>,
    /// A number that identifies the current state. The same number means the same state.
    pub version: usize,
    /// Whether the current state includes no effects, because all of them are in pairs.
    pub is_empty: bool,
    /// Whether this place is certainly never reached.
    pub is_unreachable: bool,
}

/// The variable for one side of the pair with this number.
pub fn side(pair: usize, is_success: bool) -> Ident {
    let name = if is_success { "success" } else { "failure" };
    variable(&format!("{name}{pair}"))
}

impl Situation {
    /// A place that is never reached.
    pub fn unreachable() -> Self {
        Self {
            is_unreachable: true,
            ..Self::default()
        }
    }

    /// What is known about something with this outcome.
    pub fn view(&self, link: Link) -> View {
        let known = self.known.get(&link.outcome);
        known.map_or(View::Unknown(link), |is_success| {
            View::Known(*is_success != link.is_inverted)
        })
    }

    /// The same place, if this is also the outcome of a result.
    pub fn with(&self, result: usize, is_success: bool) -> Self {
        let mut situation = self.clone();
        if let Some(link) = situation.results.get(&result) {
            let is_success = is_success != link.is_inverted;
            situation.learn(link.outcome, is_success);
        }
        situation
    }

    /// Records an outcome and everything that follows from it.
    fn learn(&mut self, outcome: usize, is_success: bool) {
        let mut facts = vec![(outcome, is_success)];
        while let Some(fact) = facts.pop() {
            if self.known.contains_key(&fact.0) {
                continue;
            }
            self.known.insert(fact.0, fact.1);
            for [first, second] in &self.conflicts {
                for (one, other) in [(first, second), (second, first)] {
                    if *one == fact {
                        facts.push((other.0, !other.1));
                    }
                }
            }
        }
    }

    /// Whether two results never have these outcomes at the same time.
    pub fn never(&self, first: View, is_first: bool, second: View, is_second: bool) -> bool {
        match (first, second) {
            (View::Known(is_success), _) if is_success != is_first => true,
            (_, View::Known(is_success)) if is_success != is_second => true,
            (View::Unknown(first), View::Unknown(second)) => {
                let first = (first.outcome, is_first != first.is_inverted);
                let second = (second.outcome, is_second != second.is_inverted);
                first.0 == second.0 && first.1 != second.1 || self.excludes(first, second)
            }
            _ => false,
        }
    }

    /// Whether two outcomes are never like this at the same time.
    pub fn excludes(&self, first: (usize, bool), second: (usize, bool)) -> bool {
        let is_false = |(outcome, is_success)| self.known.get(&outcome) == Some(&!is_success);
        let conflict = if first < second {
            [first, second]
        } else {
            [second, first]
        };
        is_false(first) || is_false(second) || self.conflicts.contains(&conflict)
    }

    /// Whether a variable for a pair from this number on exists only in an inner scope.
    pub fn has_pairs(&self, first: usize) -> bool {
        self.pairs.range(first..).next().is_some()
    }

    /// The variables that an expression has to return if its own scope creates pairs from this number
    /// on. This is both a pattern and an expression.
    pub fn variables(&self, first: usize) -> TokenStream {
        let state = state();
        if !self.has_pairs(first) {
            return state.into_token_stream();
        }
        let pairs = self.pairs.range(first..).map(|(pair, _)| {
            let (success, failure) = (side(*pair, true), side(*pair, false));
            quote!(#success, #failure)
        });
        quote!((#state, #(#pairs),*))
    }

    /// The effects in a pair, as far as it is known which side applies.
    pub fn effects(&self, pair: usize) -> TokenStream {
        let outcome = self.pairs.get(&pair);
        let outcome = outcome.and_then(|outcome| self.known.get(outcome));
        if let Some(is_success) = outcome {
            return side(pair, *is_success).into_token_stream();
        }
        let (success, failure) = (side(pair, true), side(pair, false));
        quote!(::efekt::__private::either(&#success, &#failure))
    }

    /// The sum of the current state and of pairs, unless that is only the current state.
    pub fn sum(&self, pairs: impl IntoIterator<Item = usize>) -> Option<TokenStream> {
        let mut pairs = pairs.into_iter().map(|pair| self.effects(pair)).peekable();
        pairs.peek()?;
        let state = (!self.is_empty).then(|| state().into_token_stream());
        add(state.into_iter().chain(pairs))
    }

    /// The pairs that are not known at another place, although it can be reached from here.
    pub fn missing_in(&self, target: &Self) -> BTreeSet<usize> {
        debug_assert!(
            target
                .pairs
                .keys()
                .all(|pair| self.pairs.contains_key(pair)),
            "the state must not include pairs that are still expected",
        );
        let pairs = self.pairs.keys();
        let missing = pairs.filter(|pair| !target.pairs.contains_key(pair));
        missing.copied().collect()
    }
}

/// The sum of several states.
pub fn add(states: impl IntoIterator<Item = TokenStream>) -> Option<TokenStream> {
    let states = states.into_iter();
    states.reduce(|sum, state| quote!(::efekt::__private::plus(&#sum, &#state)))
}
