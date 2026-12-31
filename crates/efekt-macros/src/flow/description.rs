//! How to describe what a function does to the compiler.
//!
//! The description consists of calls of the functions in `efekt::__private`. Their types are the
//! states in which the function can be. A loop is described twice: first a single iteration on its
//! own, which begins without any effect, and then the loop itself, which begins with the effects of
//! all iterations that can come before. For a loop within other loops, the first description is
//! enough for all of them, so that the size of the description grows with the square of the depth at
//! most.
//!
//! What a function does can depend on the outcome of a result that it has stored before. Which outcomes
//! are known, and which are not yet, is a [`Situation`]. It changes only while the description is
//! written, so that it needs no types.

use std::collections::BTreeSet;

use proc_macro2::{Ident, Span, TokenStream};
use quote::{ToTokens, quote};
use syn::Attribute;

use super::Place;
use super::situation::{Knowledge, Situation, failure, success};
use super::steps::{
    Branch, Condition, Ending, Extent, Head, Jump, Kind, Loop, Reach, Step, Steps, Uses, any,
    inspected,
};
use crate::grade::Grade;
use crate::names;

/// Describes the steps of a function that has a contract.
pub fn describe(steps: &Steps, uses: &Uses, contract: &Grade) -> TokenStream {
    let (state, empty) = (state(), empty());
    let mut describer = Describer {
        is_checked: true,
        is_by_outcome: contract.is_by_outcome(),
        ..Describer::new(uses)
    };
    let checks = describer.steps(steps);
    let empty = (!uses.is_empty()).then(|| quote!(let #empty = #state;));
    quote! {
        let #state = ::efekt::__private::start::<#contract>();
        #empty
        #checks
    }
}

/// The variable that holds the current state.
pub fn state() -> Ident {
    variable("state")
}

/// The variable that holds the state in which a single iteration starts.
fn start() -> Ident {
    variable("start")
}

/// The variable that holds a state without any effect.
fn empty() -> Ident {
    variable("empty")
}

pub fn variable(name: &str) -> Ident {
    names::variable(name, Span::call_site())
}

/// The jumps that leave a scope or continue a loop, each with a slot for its state.
struct Exits {
    scope: usize,
    /// What is known where the jumps lead to.
    target: Situation,
    /// Nothing if the jumps do not matter for the current description.
    breaks: Option<Vec<Exit>>,
    continues: Option<Vec<Exit>>,
}

struct Exit {
    slot: Ident,
    conditions: Vec<Attribute>,
}

/// A way to the same place as others.
struct Edge {
    conditions: Vec<Attribute>,
    /// Statements after which the variables of the situation exist.
    text: TokenStream,
    situation: Situation,
}

/// A pair of values, and what is known if the condition is true and if it is false.
struct Decision {
    text: TokenStream,
    yes: Situation,
    no: Situation,
}

struct Describer<'a> {
    /// Whether the states are compared with the contract.
    is_checked: bool,
    /// Whether the contract makes a difference between a success and an error.
    is_by_outcome: bool,
    exits: Vec<Exits>,
    /// The number of slots.
    count: usize,
    /// Whether the iterations of the current loop have been described.
    is_in_loop: bool,
    uses: &'a Uses,
    /// What is known at the current place.
    situation: Situation,
    /// The number of pairs so far.
    pairs: usize,
    /// The position of the last use that has been described.
    position: usize,
}

impl<'a> Describer<'a> {
    fn new(uses: &'a Uses) -> Self {
        Self {
            is_checked: false,
            is_by_outcome: false,
            exits: Vec::new(),
            count: 0,
            is_in_loop: false,
            uses,
            situation: Situation::default(),
            pairs: 0,
            position: 0,
        }
    }

    /// Where the outcome of a result matters next.
    fn next_use(&self, result: usize) -> Option<usize> {
        let mut uses = self.uses.get(&result)?.iter();
        uses.find(|position| **position > self.position).copied()
    }

    /// Describes steps as statements. Those that are never reached are left out.
    fn steps(&mut self, steps: &Steps) -> TokenStream {
        let mut text = TokenStream::new();
        for step in steps {
            if self.situation.is_unreachable {
                break;
            }
            text.extend(self.step(step));
        }
        text
    }

    fn step(&mut self, step: &Step) -> TokenStream {
        let Step { conditions, kind } = step;
        let state = state();
        match kind {
            Kind::Perform { slot, place } => self.perform(slot, *place, conditions),
            Kind::CanEnd(ending, place) => {
                let functions: &[_] = match ending {
                    _ if !self.is_checked => &[],
                    _ if !self.is_by_outcome => &["can_end"],
                    Ending::Success => &["can_succeed"],
                    Ending::Failure => &["can_fail"],
                    Ending::Either => &["can_succeed", "can_fail"],
                };
                let checks = functions.iter().map(|function| {
                    let check = self.check(*place, function, &state, None);
                    quote!(#(#conditions)* #check;)
                });
                checks.collect()
            }
            Kind::Jump(jump) => {
                let exits = self.leave(jump).into_iter().map(|(slot, target)| {
                    let settlement = settle(&self.situation, &target);
                    let leave = quote!(::efekt::__private::leave(&#state, &#slot));
                    if settlement.is_empty() {
                        quote!(#(#conditions)* #leave;)
                    } else {
                        quote!(#(#conditions)* { #settlement #leave; })
                    }
                });
                exits.collect()
            }
            Kind::Aside(steps) => {
                let situation = self.situation.clone();
                let steps = self.steps(steps);
                self.situation = situation;
                quote!(#(#conditions)* { #steps })
            }
            Kind::Diverge => {
                self.situation.is_unreachable = conditions.is_empty();
                quote!(#(#conditions)* let #state = ::efekt::__private::unreachable();)
            }
            Kind::Store {
                result,
                slot,
                place,
            } => {
                if conditions.is_empty() {
                    return self.store(*result, slot, *place);
                }
                self.situation.results.insert(*result, Knowledge::Nothing);
                self.perform(slot, *place, conditions)
            }
            Kind::Learn(result, outcome) => {
                let outcome = outcome.filter(|_| conditions.is_empty());
                let knowledge = outcome.map_or(Knowledge::Nothing, Knowledge::Outcome);
                self.situation.results.insert(*result, knowledge);
                TokenStream::new()
            }
            Kind::Copy { from, to, position } => {
                self.position = self.position.max(*position);
                let knowledge = if conditions.is_empty() {
                    self.situation.knowledge(*from)
                } else {
                    Knowledge::Nothing
                };
                self.situation.results.insert(*to, knowledge);
                TokenStream::new()
            }
            Kind::Forget(results) => {
                let mut target = self.situation.clone();
                for result in results {
                    target.results.remove(result);
                }
                let settlement = settle(&self.situation, &target);
                target.is_empty &= settlement.is_empty();
                self.situation = target;
                settlement
            }
            _ if conditions.is_empty() => {
                let first = self.pairs;
                let next = self.expression(kind);
                let variables = self.situation.variables(first);
                quote!(let #variables = #next;)
            }
            _ => self.conditional(kind, conditions),
        }
    }

    /// Describes a step that not every compilation contains.
    ///
    /// What is known before has to remain true either way.
    fn conditional(&mut self, kind: &Kind, conditions: &[Attribute]) -> TokenStream {
        let state = state();
        let mut results = BTreeSet::new();
        kind.inspected(&mut results);
        let settlement = self.include(&results);
        let mut situation = self.situation.clone();
        situation.is_empty = false;
        let first = self.pairs;
        let next = self.expression(kind);
        let variables = self.situation.variables(first);
        let end = settle(&self.situation, &situation);
        self.situation = situation;
        let next = if end.is_empty() {
            next
        } else {
            quote!({ let #variables = #next; #end #state })
        };
        quote!(#settlement #(#conditions)* let #state = #next;)
    }

    /// Describes a step that has a new state as its value.
    fn expression(&mut self, kind: &Kind) -> TokenStream {
        match kind {
            Kind::Either(branches) => {
                let (situation, first) = (self.situation.clone(), self.pairs);
                let edges = branches.iter().map(|branch| {
                    let Branch { conditions, steps } = branch;
                    self.edge(conditions, situation.clone(), TokenStream::new(), steps)
                });
                let edges = edges.collect();
                let joined = self.join(edges, first, first);
                quote!({ #joined })
            }
            Kind::Select(condition, branches) => self.select(condition, branches),
            Kind::AnyOrder(left, right) => self.any_order(left, right),
            Kind::If(condition, then, otherwise) => self.decide(condition, then, otherwise),
            Kind::Block { scope, steps } => self.block(*scope, steps),
            Kind::Loop(iteration) if !self.is_checked || self.is_in_loop => self.repeat(iteration),
            Kind::Loop(iteration) => {
                let (state, start) = (state(), start());
                let mut iterations = TokenStream::new();
                describe_iterations(kind, self.uses, &mut iterations);
                self.is_in_loop = true;
                let description = self.repeat(iteration);
                self.is_in_loop = false;
                quote!({
                    let #start = ::efekt::__private::fresh(&#state);
                    #iterations
                    #description
                })
            }
            _ => unreachable!("this step has no value"),
        }
    }

    fn perform(&mut self, slot: &Ident, place: Place, conditions: &[Attribute]) -> TokenStream {
        let state = state();
        let next = place.call("after", &[&state, slot]);
        self.situation.is_empty = false;
        let check = self.is_checked.then(|| {
            let check = self.check(place, "within_budget", &state, Some(slot));
            quote!(#(#conditions)* #check;)
        });
        quote!(#(#conditions)* let #state = #next; #check)
    }

    /// Describes an operation whose outcome matters only later.
    ///
    /// The current state becomes a part of the new pair, so that whoever learns the outcome right after
    /// the operation has nothing to add.
    fn store(&mut self, result: usize, slot: &Ident, place: Place) -> TokenStream {
        let (state, empty) = (state(), empty());
        let pair = self.pairs;
        self.pairs += 1;
        let (success, failure) = (success(pair), failure(pair));
        let outcomes = place.call("outcomes", &[&state, slot]);
        let checks = self.is_checked.then(|| {
            let checks = [&success, &failure];
            let checks = checks.map(|state| self.check(place, "within_budget", state, Some(slot)));
            quote!(#(#checks;)*)
        });
        self.situation.results.insert(result, Knowledge::Pair(pair));
        self.situation.is_empty = true;
        quote! {
            let (#success, #failure) = #outcomes;
            #checks
            let #state = #empty;
        }
    }

    /// Compares a state with the contract, together with everything that the pairs contain.
    fn check(
        &self,
        place: Place,
        function: &str,
        state: &Ident,
        slot: Option<&Ident>,
    ) -> TokenStream {
        let Some(total) = self.total(state) else {
            let variables: Vec<_> = [state].into_iter().chain(slot).collect();
            return place.call(function, &variables);
        };
        let state = self::state();
        let variables: Vec<_> = [&state].into_iter().chain(slot).collect();
        let check = place.call(function, &variables);
        quote!({ let #state = #total; #check })
    }

    /// The sum of a state and all pairs, if there are any.
    fn total(&self, state: &Ident) -> Option<TokenStream> {
        let is_empty = self.situation.is_empty && *state == self::state();
        sum((!is_empty).then_some(state), &self.situation.pairs())
    }

    /// Adds the effects of these results to the current state, whichever outcomes they have.
    fn include(&mut self, results: &BTreeSet<usize>) -> TokenStream {
        let pairs = self.situation.pairs_of(results);
        let target = self.situation.without_pairs(&pairs);
        let settlement = settle(&self.situation, &target);
        self.situation = target;
        settlement
    }

    /// Describes one of several ways to the same place.
    fn edge(
        &mut self,
        conditions: &[Attribute],
        situation: Situation,
        before: TokenStream,
        steps: &Steps,
    ) -> Edge {
        self.situation = situation;
        let steps = self.steps(steps);
        Edge {
            conditions: conditions.to_vec(),
            text: before.into_iter().chain(steps).collect(),
            situation: std::mem::take(&mut self.situation),
        }
    }

    /// Joins ways to the same place, as statements and a value at the end of a block.
    ///
    /// The block creates pairs from `first` on. The edges themselves create those from `inner` on.
    fn join(&mut self, edges: Vec<Edge>, first: usize, inner: usize) -> TokenStream {
        let (reachable, others): (Vec<_>, Vec<_>) = edges
            .into_iter()
            .partition(|edge| !edge.situation.is_unreachable);
        let others = others.into_iter().filter(|edge| !edge.text.is_empty());
        let others = others.map(
            |Edge {
                 conditions, text, ..
             }| quote!(#(#conditions)* { #text }),
        );
        let others: TokenStream = others.collect();
        if reachable.is_empty() {
            self.situation = Situation::unreachable();
            return quote!(#others ::efekt::__private::unreachable());
        }
        if let [
            Edge {
                conditions,
                text,
                situation,
            },
        ] = &*reachable
            && conditions.is_empty()
        {
            let variables = situation.variables(first);
            self.situation = situation.clone();
            return quote!(#others #text #variables);
        }
        let plan = self.plan(&reachable, inner);
        let joined = match plan.pair {
            Some(pair) => self.join_as_pair(&reachable, &plan, pair),
            None => join_as_state(&reachable, &plan),
        };
        self.situation = plan.situation;
        let (state, variables) = (state(), self.situation.variables(first));
        if plan.pair.is_some() {
            let empty = empty();
            quote!(#others #joined let #state = #empty; #variables)
        } else if self.situation.has_pairs(first) {
            quote!(#others let #state = { #joined }; #variables)
        } else {
            quote!(#others #joined)
        }
    }

    /// Decides what remains known where several ways meet.
    ///
    /// If they differ in what is known about several results, only one of these can have a pair, because
    /// a sum of pairs cannot tell which outcomes belong together. This is the result whose outcome
    /// matters first.
    fn plan(&self, edges: &[Edge], inner: usize) -> Plan {
        let results = edges.iter().flat_map(|edge| edge.situation.results.keys());
        let results: BTreeSet<_> = results.copied().collect();
        let known = |result| {
            let edges = edges.iter();
            edges.map(move |edge| edge.situation.knowledge(result))
        };
        let mut situation = Situation::default();
        let mut differing = Vec::new();
        for result in results {
            let knowledge = known(result).next().unwrap_or(Knowledge::Nothing);
            let is_local = matches!(knowledge, Knowledge::Pair(pair) if pair >= inner);
            if known(result).all(|other| other == knowledge) && !is_local {
                situation.results.insert(result, knowledge);
            } else {
                situation.results.insert(result, Knowledge::Nothing);
                differing.push(result);
            }
        }
        let uses = differing
            .iter()
            .filter_map(|result| Some((self.next_use(*result)?, *result)));
        let source = uses.min().map(|(_, result)| result);
        if let Some(source) = source {
            for result in differing {
                let mut pairs = known(result).zip(known(source));
                let is_same =
                    pairs.all(|(this, other)| this == other && this != Knowledge::Nothing);
                if is_same || result == source {
                    let pair = Knowledge::Pair(self.pairs);
                    situation.results.insert(result, pair);
                }
            }
            situation.is_empty = true;
        }
        Plan {
            pair: source.map(|_| self.pairs),
            sides: source.map_or_else(Vec::new, |source| known(source).collect()),
            situation,
        }
    }

    /// Joins several ways into the pair of a result, as statements that declare its variables.
    fn join_as_pair(&mut self, edges: &[Edge], plan: &Plan, pair: usize) -> TokenStream {
        self.pairs = pair + 1;
        let (state, joined) = (state(), variable("joined"));
        let (success, failure) = (success(pair), failure(pair));
        let edges = edges.iter().zip(&plan.sides).map(|(edge, side)| {
            let Edge {
                conditions,
                text,
                situation,
            } = edge;
            let mut target = plan.situation.clone();
            let mut sides = [Some(quote!(#state)), Some(quote!(#state))];
            match side {
                Knowledge::Nothing => {}
                Knowledge::Outcome(is_success) => sides[usize::from(*is_success)] = None,
                Knowledge::Pair(old) => {
                    target.results.insert(usize::MAX, Knowledge::Pair(*old));
                    let others = situation.pairs();
                    let others = others.difference(&target.pairs()).count();
                    let is_empty = situation.is_empty && others == 0;
                    sides = [self::success(*old), self::failure(*old)].map(|side| {
                        Some(if is_empty {
                            quote!(#side)
                        } else {
                            quote!(::efekt::__private::plus(&#state, &#side))
                        })
                    });
                }
            }
            let settlement = settle(situation, &target);
            let sides = [&success, &failure].into_iter().zip(sides);
            let sides = sides.map(|(before, side)| {
                let side = side.map(|side| quote!(::efekt::__private::either(&#before, &#side)));
                side.unwrap_or_else(|| quote!(#before))
            });
            quote! {
                #(#conditions)*
                let (#success, #failure) = { #text #settlement (#(#sides),*) };
            }
        });
        let edges: TokenStream = edges.collect();
        quote! {
            let #joined = ::efekt::__private::unreachable();
            let (#success, #failure) = (#joined, #joined);
            #edges
        }
    }

    /// Describes branches of which the outcome of a condition excludes some.
    fn select(&mut self, condition: &Condition, branches: &[(Reach, Branch)]) -> TokenStream {
        let (yes, no) = (variable("yes"), variable("no"));
        let first = self.pairs;
        let decision = self.condition(condition);
        let inner = self.pairs;
        let edges = branches.iter().map(|(reach, branch)| {
            let Reach { success, failure } = reach;
            let outcomes = [success, failure].map(|extent| *extent != Extent::Nothing);
            let (text, situation) = self.part(&decision, outcomes, first);
            let before = enter(&situation, first, &text);
            self.edge(&branch.conditions, situation, before, &branch.steps)
        });
        let edges = edges.collect();
        let joined = self.join(edges, first, inner);
        let text = decision.text;
        quote!({ let (#yes, #no) = #text; #joined })
    }

    /// The state after some of the outcomes of a condition, whose states are in variables.
    fn part(
        &mut self,
        decision: &Decision,
        [has_successes, has_failures]: [bool; 2],
        first: usize,
    ) -> (TokenStream, Situation) {
        let Decision { yes, no, .. } = decision;
        let variables = (variable("yes"), variable("no"));
        match (has_successes, has_failures) {
            (true, false) => (variables.0.into_token_stream(), yes.clone()),
            (false, true) => (variables.1.into_token_stream(), no.clone()),
            (false, false) => (
                quote!(::efekt::__private::unreachable()),
                Situation::unreachable(),
            ),
            (true, true) => {
                let inner = self.pairs;
                let edges =
                    [(variables.0, yes), (variables.1, no)].map(|(variable, situation)| Edge {
                        conditions: Vec::new(),
                        text: enter(situation, first, &variable),
                        situation: situation.clone(),
                    });
                let joined = self.join(edges.into(), first, inner);
                let situation = std::mem::take(&mut self.situation);
                (quote!({ #joined }), situation)
            }
        }
    }

    /// Describes a condition and what follows if it is true or false.
    fn decide(&mut self, condition: &Condition, then: &Steps, otherwise: &Steps) -> TokenStream {
        let (state, no) = (state(), variable("no"));
        if let Condition::Succeeds { slot, place } = condition
            && !self.is_checked
            && then.is_empty()
            && only_ends(otherwise)
        {
            self.situation.is_empty = false;
            return place.call("succeeded", &[&state, slot]);
        }
        let first = self.pairs;
        let decision = self.condition(condition);
        let inner = self.pairs;
        let variables = decision.yes.variables(first);
        let before = enter(&decision.no, first, &no);
        let then = self.edge(&[], decision.yes, TokenStream::new(), then);
        let otherwise = self.edge(&[], decision.no, before, otherwise);
        let joined = self.join(vec![then, otherwise], first, inner);
        let text = decision.text;
        quote!({ let (#variables, #no) = #text; #joined })
    }

    /// Describes both orders of two parts.
    fn any_order(&mut self, left: &Steps, right: &Steps) -> TokenStream {
        let state = state();
        let mut results = BTreeSet::new();
        inspected(left, &mut results);
        inspected(right, &mut results);
        let settlement = self.include(&results);
        let situation = self.situation.clone();
        let mut is_reachable = false;
        let orders = [(left, right), (right, left)].map(|(first, second)| {
            self.situation = situation.clone();
            let (first, second) = (self.steps(first), self.steps(second));
            is_reachable |= !self.situation.is_unreachable;
            let end = settle(&self.situation, &situation);
            quote!(&{ #first #second #end #state })
        });
        self.situation = situation;
        self.situation.is_empty = false;
        self.situation.is_unreachable = !is_reachable;
        quote!({ #settlement ::efekt::__private::either(#(#orders),*) })
    }

    /// Describes a block with a label.
    fn block(&mut self, scope: usize, steps: &Steps) -> TokenStream {
        let state = state();
        let first = self.pairs;
        let mut results = BTreeSet::new();
        inspected(steps, &mut results);
        let mut target = self.situation.clone();
        target = target.without_pairs(&target.pairs_of(&results));
        target.is_empty = false;
        self.exits.push(Exits {
            scope,
            target: target.clone(),
            breaks: Some(Vec::new()),
            continues: None,
        });
        let steps = self.steps(steps);
        let breaks = self.exits.pop().and_then(|exits| exits.breaks);
        if breaks.as_ref().is_none_or(Vec::is_empty) {
            let variables = self.situation.variables(first);
            return quote!({ #steps #variables });
        }
        let end = settle(&self.situation, &target);
        self.situation = target;
        let (slots, arrivals) = arrive(breaks);
        quote!({
            #slots
            let #state = { #steps #end #state };
            #arrivals
            #state
        })
    }

    /// Creates a slot for each scope that the jump can lead to, unless the scope does not matter.
    fn leave(&mut self, jump: &Jump) -> Vec<(Ident, Situation)> {
        let mut slots = Vec::new();
        for exits in &mut self.exits {
            let target = &exits.target;
            let exits = match jump {
                _ if !jump.scopes.contains(&exits.scope) => None,
                Jump {
                    is_continue: true, ..
                } => exits.continues.as_mut(),
                _ => exits.breaks.as_mut(),
            };
            if let Some(exits) = exits {
                let slot = variable(&format!("exit{}", self.count));
                self.count += 1;
                slots.push((slot.clone(), target.clone()));
                exits.push(Exit {
                    slot,
                    conditions: jump.conditions.clone(),
                });
            }
        }
        slots
    }

    /// Describes the states in which a condition is true and false.
    #[expect(clippy::too_many_lines, reason = "there is one arm for each condition")]
    fn condition(&mut self, condition: &Condition) -> Decision {
        let (state, yes, no, other) = (state(), variable("yes"), variable("no"), variable("other"));
        let first = self.pairs;
        match condition {
            Condition::Evaluate(steps) => {
                let steps = self.steps(steps);
                let situation = std::mem::take(&mut self.situation);
                let variables = situation.variables(first);
                Decision {
                    text: quote!({ #steps (#variables, #variables) }),
                    yes: situation.clone(),
                    no: situation,
                }
            }
            Condition::Known(is_true) => self.known(*is_true),
            Condition::Not(condition) => {
                let Decision {
                    text,
                    yes: is_true,
                    no: is_false,
                } = self.condition(condition);
                Decision {
                    text: quote!({ let (#yes, #no) = #text; (#no, #yes) }),
                    yes: is_false,
                    no: is_true,
                }
            }
            Condition::And(left, right) => {
                let left = self.condition(left);
                let inner = self.pairs;
                self.situation = left.yes.clone();
                let right = self.condition(right);
                let variables = left.yes.variables(first);
                let is_true = repack(&yes, &right.yes, inner, first);
                let edges = [(left.no, first, &no), (right.no, inner, &other)];
                let (is_false, situation) = self.join_values(edges, first, inner);
                let (left, right_text) = (left.text, right.text);
                Decision {
                    text: quote!({
                        let (#variables, #no) = #left;
                        let (#yes, #other) = #right_text;
                        (#is_true, #is_false)
                    }),
                    yes: right.yes,
                    no: situation,
                }
            }
            Condition::Or(left, right) => {
                let left = self.condition(left);
                let inner = self.pairs;
                self.situation = left.no.clone();
                let right = self.condition(right);
                let variables = left.no.variables(first);
                let is_false = repack(&no, &right.no, inner, first);
                let edges = [(left.yes, first, &yes), (right.yes, inner, &other)];
                let (is_true, situation) = self.join_values(edges, first, inner);
                let (left, right_text) = (left.text, right.text);
                Decision {
                    text: quote!({
                        let (#yes, #variables) = #left;
                        let (#other, #no) = #right_text;
                        (#is_true, #is_false)
                    }),
                    yes: situation,
                    no: right.no,
                }
            }
            Condition::After(steps, condition) => {
                let steps = self.steps(steps);
                let inner = self.pairs;
                let decision = self.condition(condition);
                let text = decision.text;
                let is_true = repack(&yes, &decision.yes, inner, first);
                let is_false = repack(&no, &decision.no, inner, first);
                Decision {
                    text: if inner == first {
                        quote!({ #steps #text })
                    } else {
                        quote!({ #steps let (#yes, #no) = #text; (#is_true, #is_false) })
                    },
                    ..decision
                }
            }
            Condition::Succeeds { slot, place } => {
                self.situation.is_empty = false;
                let outcomes = place.call("outcomes", &[&state, slot]);
                let text = if self.is_checked {
                    let checks = [&yes, &no]
                        .map(|state| self.check(*place, "within_budget", state, Some(slot)));
                    quote!({
                        let (#yes, #no) = #outcomes;
                        #(#checks;)*
                        (#yes, #no)
                    })
                } else {
                    outcomes
                };
                Decision {
                    text,
                    yes: self.situation.clone(),
                    no: std::mem::take(&mut self.situation),
                }
            }
            Condition::Stored { result, position } => {
                self.position = self.position.max(*position);
                self.inspect(*result)
            }
            Condition::Outcome {
                success,
                failure,
                steps,
            } => {
                let mut results = BTreeSet::new();
                inspected(steps, &mut results);
                let mut target = self.situation.clone();
                target = target.without_pairs(&target.pairs_of(&results));
                target.is_empty = false;
                for scope in [success, failure] {
                    self.exits.push(Exits {
                        scope: *scope,
                        target: target.clone(),
                        breaks: Some(Vec::new()),
                        continues: None,
                    });
                }
                let steps = self.steps(steps);
                let unreachable = quote!(let #state = ::efekt::__private::unreachable(););
                let mut arrive = || {
                    let breaks = self.exits.pop().and_then(|exits| exits.breaks);
                    let situation = if breaks.as_ref().is_none_or(Vec::is_empty) {
                        Situation::unreachable()
                    } else {
                        target.clone()
                    };
                    let (slots, arrivals) = arrive(breaks);
                    (slots, quote!({ #unreachable #arrivals #state }), situation)
                };
                let (failure_slots, failures, no) = arrive();
                let (success_slots, successes, yes) = arrive();
                Decision {
                    text: quote!({
                        #success_slots
                        #failure_slots
                        { #steps }
                        (#successes, #failures)
                    }),
                    yes,
                    no,
                }
            }
            Condition::Matches(condition, reach) => {
                let decision = self.condition(condition);
                let Reach { success, failure } = reach;
                let matched = [success, failure].map(|extent| *extent != Extent::Nothing);
                let others = [success, failure].map(|extent| *extent != Extent::Everything);
                let (is_true, matching) = self.part(&decision, matched, first);
                let (is_false, other) = self.part(&decision, others, first);
                let text = decision.text;
                Decision {
                    text: quote!({
                        let (#yes, #no) = #text;
                        (#is_true, #is_false)
                    }),
                    yes: matching,
                    no: other,
                }
            }
        }
    }

    /// Describes a condition that always has the same result.
    fn known(&mut self, is_true: bool) -> Decision {
        let state = state();
        let situation = std::mem::take(&mut self.situation);
        if is_true {
            Decision {
                text: quote!((#state, ::efekt::__private::unreachable())),
                yes: situation,
                no: Situation::unreachable(),
            }
        } else {
            Decision {
                text: quote!((::efekt::__private::unreachable(), #state)),
                yes: Situation::unreachable(),
                no: situation,
            }
        }
    }

    /// Describes whether a stored result is a success. This itself has no effect.
    fn inspect(&mut self, result: usize) -> Decision {
        let state = state();
        let text = match self.situation.knowledge(result) {
            Knowledge::Outcome(is_success) => return self.known(is_success),
            Knowledge::Nothing => quote!((#state, #state)),
            Knowledge::Pair(pair) => {
                let (success, failure) = (success(pair), failure(pair));
                if self.situation.is_empty {
                    quote!((#success, #failure))
                } else {
                    let sides = [success, failure];
                    quote!((#(::efekt::__private::plus(&#state, &#sides)),*))
                }
            }
        };
        let mut yes = std::mem::take(&mut self.situation);
        yes.is_empty &= !matches!(yes.knowledge(result), Knowledge::Pair(_));
        let mut no = yes.clone();
        yes.learn(result, true);
        no.learn(result, false);
        Decision { text, yes, no }
    }

    /// Joins two values that are in variables, as an expression.
    fn join_values(
        &mut self,
        values: [(Situation, usize, &Ident); 2],
        first: usize,
        inner: usize,
    ) -> (TokenStream, Situation) {
        let edges = values.map(|(situation, first, variable)| Edge {
            conditions: Vec::new(),
            text: enter(&situation, first, variable),
            situation,
        });
        let joined = self.join(edges.into(), first, inner);
        (quote!({ #joined }), std::mem::take(&mut self.situation))
    }

    /// Describes what a single iteration does if another one can follow.
    ///
    /// The description has to be right for every iteration, so it relies on no outcome that is known
    /// before the loop.
    fn iteration(&mut self, iteration: &Loop) -> TokenStream {
        let Loop {
            scope,
            head,
            body,
            conditions,
        } = iteration;
        let (state, start) = (state(), start());
        self.situation.is_empty = !self.uses.is_empty();
        let target = self.situation.clone();
        self.exits.push(Exits {
            scope: *scope,
            target: target.clone(),
            breaks: None,
            continues: Some(Vec::new()),
        });
        let head = if let Head::While(condition) = head {
            let first = self.pairs;
            let Decision { text, yes, .. } = self.condition(condition);
            let variables = yes.variables(first);
            self.situation = yes;
            quote!(let (#variables, _) = #text;)
        } else {
            TokenStream::new()
        };
        let body = self.steps(body);
        let end = settle(&self.situation, &target);
        let continues = self.exits.pop().and_then(|exits| exits.continues);
        let (slots, arrivals) = arrive(continues);
        let name = name_of_iteration(*scope);
        quote! {
            #(#conditions)*
            let #name = {
                #slots
                let #state = #start;
                #head
                #body
                #end
                #arrivals
                #state
            };
        }
    }

    /// Describes a whole loop.
    ///
    /// What the loop inspects can matter in every iteration, so that nothing is known about it at the
    /// beginning of an iteration, unless it is known before the loop.
    fn repeat(&mut self, iteration: &Loop) -> TokenStream {
        let Loop {
            scope, head, body, ..
        } = iteration;
        let mut results = BTreeSet::new();
        iteration.inspected(&mut results);
        let settlement = self.include(&results);
        self.situation.is_empty = false;
        let situation = self.situation.clone();
        self.exits.push(Exits {
            scope: *scope,
            target: situation.clone(),
            breaks: Some(Vec::new()),
            continues: None,
        });
        let (state, before, after) = (state(), variable("before"), variable("after"));
        let iteration = name_of_iteration(*scope);
        let count = if let Head::For(Some(count)) = head {
            quote!(#count)
        } else {
            quote!(::efekt::__private::UNKNOWN)
        };
        let unreachable = quote!(::efekt::__private::unreachable());
        let (head, end, is_endless) = match head {
            Head::For(_) => {
                let completed = quote! {
                    ::efekt::__private::completed(&#before, &#iteration, &#count)
                };
                (TokenStream::new(), completed, false)
            }
            Head::While(condition) => {
                let first = self.pairs;
                let Decision { text, yes, no } = self.condition(condition);
                let variables = yes.variables(first);
                let settlement = settle(&no, &situation);
                let end = if no.is_unreachable {
                    unreachable
                } else if settlement.is_empty() {
                    quote!(#after)
                } else {
                    let enter = enter(&no, first, &after);
                    quote!({ #enter #settlement #state })
                };
                self.situation = yes;
                let head = quote!(let (#variables, #after) = #text;);
                (head, end, no.is_unreachable)
            }
            Head::Loop => (TokenStream::new(), unreachable, true),
        };
        let is_jump = |kind: &Kind| matches!(kind, Kind::Jump(_));
        let body = (self.is_checked || any(body, is_jump)).then(|| self.steps(body));
        let breaks = self.exits.pop().and_then(|exits| exits.breaks);
        self.situation = situation;
        self.situation.is_unreachable = is_endless && breaks.as_ref().is_none_or(Vec::is_empty);
        let (slots, arrivals) = arrive(breaks);
        quote!({
            #slots
            #settlement
            let #before = #state;
            let #state = ::efekt::__private::within(&#before, &#iteration, &#count);
            #head
            { #body }
            let #state = #end;
            #arrivals
            #state
        })
    }
}

/// What remains known where several ways meet.
struct Plan {
    /// The new pair that tells them apart.
    pair: Option<usize>,
    /// What each way knows about the result with this pair.
    sides: Vec<Knowledge>,
    situation: Situation,
}

/// Describes a single iteration of a loop and of every loop in it, beginning with the inner ones.
fn describe_iterations(kind: &Kind, uses: &Uses, text: &mut TokenStream) {
    for Step { kind, .. } in kind.parts().into_iter().flatten() {
        describe_iterations(kind, uses, text);
    }
    if let Kind::Loop(iteration) = kind {
        text.extend(Describer::new(uses).iteration(iteration));
    }
}

/// Joins the current states of several ways, as statements and a value.
fn join_as_state(edges: &[Edge], plan: &Plan) -> TokenStream {
    let (state, joined) = (state(), variable("joined"));
    let values = edges.iter().map(|edge| {
        let Edge {
            text, situation, ..
        } = edge;
        let settlement = settle(situation, &plan.situation);
        quote!({ #text #settlement #state })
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

/// The sum of a state and of some pairs, each of which can have either outcome.
fn sum(state: Option<&Ident>, pairs: &BTreeSet<usize>) -> Option<TokenStream> {
    let state = state.map(|state| quote!(#state));
    let sum = pairs.iter().fold(state, |sum, pair| {
        let (success, failure) = (success(*pair), failure(*pair));
        let either = quote!(::efekt::__private::either(&#success, &#failure));
        Some(match sum {
            Some(sum) => quote!(::efekt::__private::plus(&#sum, &#either)),
            None => either,
        })
    });
    sum.filter(|_| !pairs.is_empty())
}

/// Adds the pairs to the current state that are not known at another place.
fn settle(situation: &Situation, target: &Situation) -> TokenStream {
    let state = state();
    let pairs = situation.pairs();
    let others = pairs.difference(&target.pairs()).copied().collect();
    let total = sum((!situation.is_empty).then_some(&state), &others);
    total.map_or_else(TokenStream::new, |total| quote!(let #state = #total;))
}

/// Takes a value apart that contains the variables of a situation.
fn enter(situation: &Situation, first: usize, value: &impl ToTokens) -> TokenStream {
    if situation.is_unreachable {
        return TokenStream::new();
    }
    let variables = situation.variables(first);
    quote!(let #variables = #value;)
}

/// Turns a value of an inner scope into one of an outer scope, which can contain more pairs.
fn repack(variable: &Ident, situation: &Situation, inner: usize, outer: usize) -> TokenStream {
    let (before, after) = (situation.variables(inner), situation.variables(outer));
    let has_others = situation.pairs().range(outer..inner).next().is_some();
    if has_others {
        quote!({ let #before = #variable; #after })
    } else {
        quote!(#variable)
    }
}

/// Whether nothing follows these steps. If this returns `false`, nobody knows.
fn diverges(steps: &Steps) -> bool {
    matches!(
        steps.last(),
        Some(Step { conditions, kind: Kind::Diverge }) if conditions.is_empty()
    )
}

/// Whether these steps do nothing but end the function.
fn only_ends(steps: &Steps) -> bool {
    let mut others = steps
        .iter()
        .filter(|step| !matches!(step.kind, Kind::CanEnd(..)));
    others.all(|step| matches!(step.kind, Kind::Diverge)) && diverges(steps)
}

fn name_of_iteration(scope: usize) -> Ident {
    variable(&format!("iteration{scope}"))
}

/// Declares the slots of jumps, and joins their states with the current one.
fn arrive(exits: Option<Vec<Exit>>) -> (TokenStream, TokenStream) {
    let state = state();
    let exits = exits.unwrap_or_default();
    let descriptions = exits.iter().map(|Exit { slot, conditions }| {
        let declaration = quote!(#(#conditions)* let #slot = ::efekt::__private::Slot::NEW;);
        let arrival = quote! {
            #(#conditions)*
            let #state = ::efekt::__private::either(
                &#state,
                &::efekt::__private::arrive(&#slot),
            );
        };
        (declaration, arrival)
    });
    descriptions.unzip()
}
