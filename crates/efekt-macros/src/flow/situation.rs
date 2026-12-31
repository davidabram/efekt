//! What is known about stored results at a place in a function.
//!
//! A result can be created long before something depends on its outcome. Until then, the effects of its
//! operation are not part of the current state. They are in a pair of states of their own, one for each
//! outcome. The state of the function is the sum of the current state and one side of each pair:
//!
//! ```text
//! state + (success1 or failure1) + (success2 or failure2)
//! ```
//!
//! Whoever learns an outcome adds this side of the pair to the current state. Nobody has to list the
//! combinations of several outcomes, because each pair is independent of the others.

use std::collections::{BTreeMap, BTreeSet};

use proc_macro2::{Ident, TokenStream};
use quote::{ToTokens, quote};

use super::description::{state, variable};

/// What is known about the outcome of a stored result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Knowledge {
    /// It can be either one, and the current state includes the effects for both.
    Nothing,
    /// It is a success or an error, and the current state includes the effects for that.
    Outcome(bool),
    /// It can be either one, and the pair with this number has the effects for each of them.
    ///
    /// All results with the same pair have the same outcome.
    Pair(usize),
}

/// What is known where the function continues.
#[derive(Clone, Debug, Default)]
pub struct Situation {
    /// The stored results that something can still refer to.
    pub results: BTreeMap<usize, Knowledge>,
    /// Whether the current state includes no effects, because all of them are in pairs.
    pub is_empty: bool,
    /// Whether this place is certainly never reached.
    pub is_unreachable: bool,
}

/// The variable for the state after a success of the pair with this number.
pub fn success(pair: usize) -> Ident {
    variable(&format!("success{pair}"))
}

/// The variable for the state after an error of the pair with this number.
pub fn failure(pair: usize) -> Ident {
    variable(&format!("failure{pair}"))
}

impl Situation {
    /// A place that is never reached.
    pub fn unreachable() -> Self {
        Self {
            is_unreachable: true,
            ..Self::default()
        }
    }

    /// What is known about a result. Whatever is not listed is part of the current state.
    pub fn knowledge(&self, result: usize) -> Knowledge {
        self.results
            .get(&result)
            .copied()
            .unwrap_or(Knowledge::Nothing)
    }

    /// The pairs whose effects are not part of the current state.
    pub fn pairs(&self) -> BTreeSet<usize> {
        let pairs = self
            .results
            .values()
            .filter_map(|knowledge| match knowledge {
                Knowledge::Pair(pair) if !self.is_unreachable => Some(*pair),
                _ => None,
            });
        pairs.collect()
    }

    /// Whether there are pairs from this number on.
    pub fn has_pairs(&self, first: usize) -> bool {
        self.pairs().range(first..).next().is_some()
    }

    /// The variables that an expression has to return if its own scope creates pairs from this number
    /// on. This is both a pattern and an expression.
    pub fn variables(&self, first: usize) -> TokenStream {
        let state = state();
        if !self.has_pairs(first) {
            return state.into_token_stream();
        }
        let pairs = self.pairs();
        let pairs = pairs.range(first..).map(|pair| {
            let (success, failure) = (success(*pair), failure(*pair));
            quote!(#success, #failure)
        });
        quote!((#state, #(#pairs),*))
    }

    /// Records the outcome of a result, and of all others that have the same one.
    pub fn learn(&mut self, result: usize, is_success: bool) {
        let previous = self.knowledge(result);
        self.results.insert(result, Knowledge::Outcome(is_success));
        if let Knowledge::Pair(_) = previous {
            for knowledge in self.results.values_mut() {
                if *knowledge == previous {
                    *knowledge = Knowledge::Outcome(is_success);
                }
            }
        }
    }

    /// The same place, if the current state included the effects of these pairs.
    pub fn without_pairs(&self, pairs: &BTreeSet<usize>) -> Self {
        let mut situation = self.clone();
        for knowledge in situation.results.values_mut() {
            if matches!(knowledge, Knowledge::Pair(pair) if pairs.contains(pair)) {
                *knowledge = Knowledge::Nothing;
            }
        }
        situation.is_empty &= self.pairs().is_disjoint(pairs);
        situation
    }

    /// The pairs of these results.
    pub fn pairs_of(&self, results: &BTreeSet<usize>) -> BTreeSet<usize> {
        let pairs = results
            .iter()
            .filter_map(|result| match self.knowledge(*result) {
                Knowledge::Pair(pair) => Some(pair),
                _ => None,
            });
        pairs.collect()
    }
}
