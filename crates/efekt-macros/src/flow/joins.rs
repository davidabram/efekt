//! What remains known where several ways through a function meet.

use std::collections::{BTreeMap, BTreeSet};

use proc_macro2::{Ident, TokenStream};
use quote::{ToTokens, quote};
use syn::Attribute;

use super::description::{Describer, fresh, state, variable};
use super::situation::{Conflict, Link, Situation, View, add, side};

/// A way to the same place as others.
pub struct Edge {
    pub conditions: Vec<Attribute>,
    /// Statements that declare the variables with which this way begins.
    pub enter: TokenStream,
    /// What happens on this way, as statements.
    pub text: TokenStream,
    pub situation: Situation,
}

/// The outcome that tells several ways apart.
///
/// The effects of the ways become a new pair. Only one outcome can do that, because each pair depends
/// on a single one.
struct Source {
    outcome: usize,
    /// What each way knows about it.
    views: Views,
}

/// What each of several ways knows about the outcome of the same result, if anything.
type Views = Vec<Option<View>>;

impl Describer<'_> {
    /// Joins ways to the same place, as statements and a value at the end of a block.
    ///
    /// The block creates pairs from `first` on. The ways themselves create those from `inner` on.
    pub fn join(&mut self, edges: Vec<Edge>, first: usize, inner: usize) -> TokenStream {
        let (edges, others): (Vec<_>, Vec<_>) = edges
            .into_iter()
            .partition(|edge| !edge.situation.is_unreachable);
        let others: TokenStream = others.iter().map(Edge::aside).collect();
        if let [edge] = &*edges
            && edge.conditions.is_empty()
        {
            let Edge { enter, text, .. } = edge;
            self.situation = edge.situation.clone();
            let absorbed = self.absorb();
            let variables = self.situation.variables(first);
            return quote!(#others #enter #text #absorbed #variables);
        }
        let Some(edge) = edges.first() else {
            self.situation = Situation::unreachable();
            return quote!(#others ::efekt::__private::unreachable());
        };

        let mut situation = common(&edges, inner);
        let source = self.source(&edges, &mut situation);
        let is_same = |other: &Edge| {
            other.situation.version == edge.situation.version
                && other.situation.pairs.len() == situation.pairs.len()
        };
        let enter = &edge.enter;
        if edges.iter().all(is_same) {
            let asides: TokenStream = edges.iter().map(Edge::aside).collect();
            let variables = situation.variables(first);
            self.situation = situation;
            return quote!(#others #asides #enter #variables);
        }
        self.release(&edges, &mut situation, |describer, situation, outcome| {
            let mut results = situation.results.iter();
            !results.any(|(result, link)| {
                link.outcome == outcome && describer.next_use(*result).is_some()
            })
        });
        let enter = situation.has_pairs(first..).then_some(enter);
        let state = state();
        let Some(source) = source else {
            let joined = states(&edges, &situation);
            self.situation = situation;
            self.change(false);
            let variables = self.situation.variables(first);
            return match enter {
                None => quote!(#others #joined),
                Some(enter) => {
                    let before = variable("joined");
                    quote!(#others let #before = { #joined }; #enter let #state = #before; #variables)
                }
            };
        };
        let pair = self.pair();
        let sides = sides(&edges, &situation, &source, pair);
        situation.pairs.insert(pair, source.outcome);
        self.situation = situation;
        self.change(true);
        let sides_of_pair = [true, false].map(|is_success| side(pair, is_success));
        let both = either(sides_of_pair.map(|side| Some(side.into_token_stream())));
        let (variables, fresh) = (self.situation.variables(first), fresh(&both));
        quote!(#others #sides #enter let #state = #fresh; #variables)
    }

    /// Adds pairs to the current state whose outcome is known, unless another way still needs them.
    fn absorb(&mut self) -> TokenStream {
        let Situation { known, pairs, .. } = &self.situation;
        let pairs = pairs.range(self.branch..);
        let pairs = pairs.filter(|(_, outcome)| known.contains_key(outcome));
        let pairs: Vec<_> = pairs.map(|(pair, _)| *pair).collect();
        self.include(&pairs)
    }

    /// Finds the outcome that tells the ways apart, and the results that depend on it.
    ///
    /// The effects that belong to a new outcome are no longer in the pairs of others.
    fn source(&mut self, edges: &[Edge], situation: &mut Situation) -> Option<Source> {
        let known = situation.results.values().map(|link| link.outcome);
        let known = known.chain(situation.pairs.values().copied());
        let known: BTreeSet<_> = known.collect();
        let known = known.into_iter().map(|outcome| {
            let link = Link::new(outcome);
            let views = edges.iter().map(|edge| Some(edge.situation.view(link)));
            (outcome, views.collect())
        });
        let mut known: Vec<(usize, Views)> = known.collect();
        let mut source = None;
        for (result, views) in self.different(edges, situation) {
            let related = known.iter().find_map(|(outcome, others)| {
                let is_inverted = relation(&views, others)?;
                Some(Link {
                    outcome: *outcome,
                    is_inverted,
                })
            });
            let link = related.unwrap_or_else(|| {
                let outcome = self.outcome();
                known.push((outcome, views.clone()));
                Link::new(outcome)
            });
            situation.results.insert(result, link);
            if source.is_some() {
                continue;
            }
            if related.is_none() {
                self.release(edges, situation, |_, _, _| true);
                let is_part = |outcome: usize| {
                    let mut views = views.iter().flatten();
                    views.any(|view| matches!(view, View::Unknown(link) if link.outcome == outcome))
                };
                let first = self.scope;
                let pairs = &mut situation.pairs;
                pairs.retain(|pair, outcome| *pair < first || !is_part(*outcome));
            }
            let views = known.iter().find(|(outcome, _)| *outcome == link.outcome);
            source = views.map(|(outcome, views)| Source {
                outcome: *outcome,
                views: views.clone(),
            });
        }
        situation.conflicts.extend(conflicts(edges, &known));
        source.or_else(|| self.shared(edges, situation))
    }

    /// Finds an outcome that all ways leave open, although one of them has effects that depend on it.
    fn shared(&self, edges: &[Edge], situation: &Situation) -> Option<Source> {
        let missing = edges.iter().flat_map(|Edge { situation: way, .. }| {
            let pairs = way.missing_in(situation).into_iter();
            pairs.filter_map(|pair| way.pairs.get(&pair))
        });
        let missing: BTreeSet<_> = missing.collect();
        let results = situation.results.iter();
        let results = results.filter(|(_, link)| missing.contains(&link.outcome));
        let uses =
            results.filter_map(|(result, link)| Some((self.next_use(*result)?, link.outcome)));
        let (_, outcome) = uses.min()?;
        let link = Link::new(outcome);
        let views = edges.iter().map(|edge| Some(edge.situation.view(link)));
        Some(Source {
            outcome,
            views: views.collect(),
        })
    }

    /// The results that matter later and of which the ways know something different.
    ///
    /// The first one is the most useful one to tell the ways apart. That is one whose outcome is known
    /// on each way, or the one that matters first.
    fn different(&mut self, edges: &[Edge], situation: &mut Situation) -> Vec<(usize, Views)> {
        let results = edges.iter().flat_map(|edge| edge.situation.results.keys());
        let results = results.filter_map(|result| Some((self.next_use(*result)?, *result)));
        let results: BTreeSet<_> = results.collect();
        let mut different = Vec::new();
        for (_, result) in results {
            let views = views(edges, result);
            if views[0].is_none() || views.iter().any(|view| *view != views[0]) {
                different.push((result, views));
            } else if !situation.results.contains_key(&result) {
                self.learn(situation, result, views[0]);
            }
        }
        different.sort_by_key(|(_, views)| {
            let is_known = |view: &_| matches!(view, Some(View::Known(_)));
            !views.iter().all(is_known)
        });
        different
    }

    /// Leaves out pairs of which some ways know the outcome, but not all of them, if a function says
    /// that their effects tell more in the states of those ways.
    fn release(
        &self,
        edges: &[Edge],
        situation: &mut Situation,
        is_released: impl Fn(&Self, &Situation, usize) -> bool,
    ) {
        let is_known = |situation: &Situation, outcome| situation.known.contains_key(&outcome);
        let pairs = situation.pairs.range(self.scope..);
        let pairs = pairs.filter(|(_, outcome)| {
            let mut edges = edges.iter();
            !is_known(situation, **outcome)
                && edges.any(|edge| is_known(&edge.situation, **outcome))
                && is_released(self, situation, **outcome)
        });
        let pairs: Vec<_> = pairs.map(|(pair, _)| *pair).collect();
        situation.pairs.retain(|pair, _| !pairs.contains(pair));
    }

    /// Records that every way knows the same about a result, although under different numbers.
    fn learn(&mut self, situation: &mut Situation, result: usize, view: Option<View>) {
        if let Some(View::Known(is_success)) = view {
            let outcome = self.outcome();
            situation.results.insert(result, Link::new(outcome));
            situation.known.insert(outcome, is_success);
        }
    }
}

/// Whether two outcomes are always the same, or `true` if they are always different.
fn relation(views: &Views, others: &Views) -> Option<bool> {
    let is_related = |is_inverted: bool| {
        views.iter().zip(others).all(|(view, other)| {
            let view = view.map(|view| if is_inverted { view.inverted() } else { view });
            view.is_some() && view == *other
        })
    };
    [false, true]
        .into_iter()
        .find(|is_inverted| is_related(*is_inverted))
}

impl Edge {
    /// What happens on this way, without any consequence for others.
    fn aside(&self) -> TokenStream {
        let Self {
            conditions,
            enter,
            text,
            ..
        } = self;
        if text.is_empty() {
            return TokenStream::new();
        }
        quote!(#(#conditions)* { #enter #text })
    }
}

/// Outcomes that exclude each other because no way has both.
fn conflicts(edges: &[Edge], known: &[(usize, Views)]) -> Vec<Conflict> {
    let is_different = |(_, views): &&(usize, Views)| views.iter().any(|view| *view != views[0]);
    let mut conflicts = Vec::new();
    for (outcome, views) in known.iter().filter(is_different) {
        for (other, others) in known {
            if outcome == other {
                continue;
            }
            for (is_success, is_other) in
                [(true, true), (true, false), (false, true), (false, false)]
            {
                let is_excluded = edges.iter().zip(views.iter().zip(others));
                let is_excluded = is_excluded.into_iter().all(|(edge, (view, other))| {
                    let (Some(view), Some(other)) = (view, other) else {
                        return false;
                    };
                    edge.situation.never(*view, is_success, *other, is_other)
                });
                if is_excluded {
                    let mut conflict = [(*outcome, is_success), (*other, is_other)];
                    conflict.sort_unstable();
                    conflicts.push(conflict);
                }
            }
        }
    }
    conflicts
}

/// What is known about the outcome of a result on each way.
fn views(edges: &[Edge], result: usize) -> Views {
    let views = edges.iter().map(|Edge { situation, .. }| {
        let link = situation.results.get(&result)?;
        Some(situation.view(*link))
    });
    views.collect()
}

/// What is the same on all ways.
fn common(edges: &[Edge], inner: usize) -> Situation {
    let mut edges = edges.iter().map(|edge| &edge.situation);
    let mut situation = edges.next().cloned().unwrap_or_default();
    situation.pairs.split_off(&inner);
    for edge in edges {
        fn retain<V: PartialEq>(all: &mut BTreeMap<usize, V>, other: &BTreeMap<usize, V>) {
            all.retain(|key, value| other.get(key) == Some(value));
        }
        retain(&mut situation.results, &edge.results);
        retain(&mut situation.known, &edge.known);
        retain(&mut situation.pairs, &edge.pairs);
        situation.conflicts.retain(|conflict| {
            let [first, second] = *conflict;
            edge.excludes(first, second)
        });
    }
    situation
}

/// Adds the pairs to the current state that are not known at another place.
pub fn settle(situation: &Situation, target: &Situation) -> TokenStream {
    if situation.is_unreachable {
        return TokenStream::new();
    }
    let state = state();
    let total = situation.sum(situation.missing_in(target));
    total.map_or_else(TokenStream::new, |total| quote!(let #state = #total;))
}

/// Joins the current states of several ways, as statements and a value.
fn states(edges: &[Edge], target: &Situation) -> TokenStream {
    let (state, joined) = (state(), variable("joined"));
    let values = edges.iter().map(|edge| {
        let Edge { enter, text, .. } = edge;
        let settlement = settle(&edge.situation, target);
        quote!({ #enter #text #settlement #state })
    });
    let values: Vec<_> = values.collect();
    if let [first, second] = &*values
        && edges.iter().all(|edge| edge.conditions.is_empty())
    {
        return quote!(::efekt::__private::either(&#first, &#second));
    }
    let values = edges.iter().zip(&values).map(|(edge, value)| {
        let conditions = &edge.conditions;
        quote! {
            #(#conditions)*
            let #joined = ::efekt::__private::either(&#joined, &#value);
        }
    });
    let values: TokenStream = values.collect();
    quote! {
        let #joined = ::efekt::__private::unreachable();
        #values
        #joined
    }
}

/// Joins several ways into the pair of an outcome, as statements that declare its variables.
fn sides(edges: &[Edge], target: &Situation, source: &Source, pair: usize) -> TokenStream {
    let (success, failure) = (side(pair, true), side(pair, false));
    let sides = edges.iter().zip(&source.views);
    let sides = sides.map(|(edge, view)| contribute(edge, target, *view));
    if edges.iter().any(|edge| !edge.conditions.is_empty()) {
        let joined = variable("joined");
        let edges = edges.iter().zip(sides).map(|(edge, (text, values))| {
            let conditions = &edge.conditions;
            let [first, second] = [(&success, &values[0]), (&failure, &values[1])]
                .map(|(before, value)| either([Some(before.to_token_stream()), value.clone()]));
            quote! {
                #(#conditions)*
                let (#success, #failure) = { #text (#first, #second) };
            }
        });
        let edges: TokenStream = edges.collect();
        return quote! {
            let #joined = ::efekt::__private::unreachable();
            let (#success, #failure) = (#joined, #joined);
            #edges
        };
    }
    let mut text = TokenStream::new();
    let mut parts: [Vec<_>; 2] = Default::default();
    for (index, (statements, values)) in sides.enumerate() {
        let name = variable(&format!("way{index}"));
        let value = match &values {
            [Some(success), Some(failure)] => {
                parts[0].push(Some(quote!(#name.0)));
                parts[1].push(Some(quote!(#name.1)));
                quote!((#success, #failure))
            }
            [success, failure] => {
                parts[0].push(success.as_ref().map(|_| name.to_token_stream()));
                parts[1].push(failure.as_ref().map(|_| name.to_token_stream()));
                quote!(#success #failure)
            }
        };
        text.extend(quote!(let #name = { #statements #value };));
    }
    let [successes, failures] = parts.map(either);
    quote!(#text let (#success, #failure) = (#successes, #failures);)
}

/// The effects of a way for both sides of a new pair, and statements that come before.
fn contribute(
    edge: &Edge,
    target: &Situation,
    view: Option<View>,
) -> (TokenStream, [Option<TokenStream>; 2]) {
    let Edge {
        enter,
        text,
        situation,
        ..
    } = edge;
    let state = state();
    let missing = situation.missing_in(target);
    let is_complete = missing.len() == situation.pairs.len();
    let (deciding, others): (Vec<_>, Vec<_>) = missing.into_iter().partition(|pair| match view {
        Some(View::Unknown(link)) => situation.pairs.get(pair) == Some(&link.outcome),
        _ => false,
    });
    let settled = situation.sum(others);
    let is_empty = situation.is_empty && is_complete && settled.is_none() && !deciding.is_empty();
    let settlement = settled.map(|total| quote!(let #state = #total;));
    let values = [true, false].map(|is_success| {
        let is_inverted = match view {
            Some(View::Known(known)) if known != is_success => return None,
            Some(View::Unknown(link)) => link.is_inverted,
            _ => false,
        };
        let state = (!is_empty).then(|| state.to_token_stream());
        let pairs = deciding.iter();
        let pairs = pairs.map(|pair| side(*pair, is_success != is_inverted).into_token_stream());
        add(state.into_iter().chain(pairs))
    });
    (quote!(#enter #text #settlement), values)
}

/// The union of several states.
fn either(states: impl IntoIterator<Item = Option<TokenStream>>) -> TokenStream {
    let union = states
        .into_iter()
        .flatten()
        .reduce(|union, state| quote!(::efekt::__private::either(&#union, &#state)));
    union.unwrap_or_else(|| quote!(::efekt::__private::unreachable()))
}

/// Declares the variables of a situation, whose values another scope returns.
pub fn enter(situation: &Situation, first: usize, value: &Ident) -> TokenStream {
    if situation.is_unreachable {
        return TokenStream::new();
    }
    let variables = situation.variables(first);
    quote!(let #variables = #value;)
}
