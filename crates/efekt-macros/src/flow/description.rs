//! How to describe what a function does to the compiler.
//!
//! The description consists of calls of the functions in `efekt::__private`. Their types are the
//! states in which the function can be. A loop is described twice: first a single iteration on its
//! own, which begins without any effect, and then the loop itself, which begins with the effects of
//! all iterations that can come before. For a loop within other loops, the first description is
//! enough for all of them, so that the size of the description grows with the square of the depth at
//! most. If a loop does nothing but perform operations, its description consists of these operations,
//! each of which counts for every iteration.
//!
//! Nothing ever reaches the description, so the borrow checker does not see it. Therefore each operation that
//! it mentions has a slot that the borrow checker does see, and another one wherever it is mentioned again.
//!
//! What a function does can depend on the outcome of a result that it has stored before. Which outcomes
//! are known, and which are not yet, is a [`Situation`]. It changes only while the description is
//! written, so that it needs no types.

use std::collections::{BTreeMap, BTreeSet};

use proc_macro2::{Ident, Span, TokenStream};
use quote::{ToTokens, quote};
use syn::Attribute;

use super::cases::{self, Case};
use super::joins::{Edge, enter, settle};
use super::situation::{Link, Situation, View, add, side};
use super::slices::Size;
use super::slots::Mentions;
use super::steps::{
    Branch, Condition, Ending, Extent, Head, Jump, Kind, Loop, Reach, Step, Steps, Uses, any,
};
use super::{Place, Tracer};
use crate::grade::Grade;
use crate::names;
use crate::symbols::{self, Symbols};

/// The description of a function.
pub struct Description {
    pub checks: TokenStream,
    pub mentions: Mentions,
    /// The names of types that stand for lengths.
    pub symbols: BTreeSet<Ident>,
}

/// Describes the steps of a function that has a contract.
///
/// With `symbols`, this happens once for each case of the lengths of these slices.
pub fn describe(tracer: &Tracer, contract: &Grade, symbols: Option<&Symbols>) -> Description {
    let (state, slot) = (state(), symbols::contract());
    let Tracer {
        steps,
        bindings,
        slices,
        ..
    } = tracer;
    let mut mentions = Mentions::default();
    let mut describe = |case: Option<&Lengths>, start: &TokenStream| {
        let mut describer = Describer {
            is_checked: true,
            is_by_outcome: contract.is_by_outcome(),
            mentions: std::mem::take(&mut mentions),
            ..Describer::new(&bindings.uses, case)
        };
        let checks = describer.steps(steps);
        mentions = describer.mentions;
        quote!(let #state = #start; #checks)
    };
    let Some(symbols) = symbols else {
        let checks = describe(None, &quote!(::efekt::__private::begin(#slot)));
        return Description {
            checks,
            mentions,
            symbols: BTreeSet::new(),
        };
    };
    let count = symbols.names().count();
    let mut cases = Case::all(&cases::cuts(steps), count);
    let contracts = cases.iter().map(|case| case.contract(contract, symbols));
    let contracts = contracts.collect::<Option<Vec<_>>>().unwrap_or_else(|| {
        cases = vec![Case::any(count)];
        vec![symbols.contract(contract)]
    });
    let mut names = BTreeSet::new();
    let mut checks = TokenStream::new();
    for (case, contract) in cases.iter().zip(contracts) {
        names.extend(case.names(symbols));
        let lengths = Lengths {
            case,
            symbols,
            calls: &slices.calls,
        };
        let start = quote!(::efekt::__private::assume::<#contract, _>(#slot));
        let description = describe(Some(&lengths), &start);
        checks.extend(quote!({ #description }));
    }
    Description {
        checks,
        mentions,
        symbols: names,
    }
}

/// The lengths of the slices in the case that is described, and what depends on them.
struct Lengths<'a> {
    case: &'a Case,
    symbols: &'a Symbols,
    calls: &'a BTreeMap<String, Vec<Option<Size>>>,
}

/// The variable that holds the current state.
pub fn state() -> Ident {
    variable("state")
}

/// The variable that holds the state in which a single iteration starts.
fn start() -> Ident {
    variable("start")
}

/// A state without any effect, which is unreachable if another one is.
///
/// The macro does not always know whether a place is reached. It depends on `#[cfg]` attributes and on
/// the number of iterations of a loop. So the types of all states have to tell.
pub fn fresh(state: &TokenStream) -> TokenStream {
    quote!(::efekt::__private::fresh(#state))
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

/// An operation whose outcome does not matter.
struct Operation {
    /// The state after it.
    next: TokenStream,
    /// A comparison of this state with the contract, unless the call already does that.
    check: Option<TokenStream>,
}

impl Operation {
    fn statements(&self, conditions: &[Attribute]) -> TokenStream {
        let (state, Self { next, check }) = (state(), self);
        let check = check.as_ref().map(|check| quote!(#(#conditions)* #check;));
        quote!(#(#conditions)* let #state = #next; #check)
    }
}

/// What is known if a condition is true, and if it is false.
struct Decision {
    /// The variables for both, or nothing if the current ones are right for both.
    text: Option<TokenStream>,
    yes: Situation,
    no: Situation,
}

pub struct Describer<'a> {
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
    lengths: Option<&'a Lengths<'a>>,
    /// What is known at the current place.
    pub situation: Situation,
    /// The number of pairs, of outcomes and of states so far.
    pairs: usize,
    outcomes: usize,
    versions: usize,
    /// The first pair that only the current branch knows. All others should remain, because the
    /// other branches may not know their outcome.
    pub branch: usize,
    /// The first pair that only the current scope knows. All others have to remain, because the place
    /// where the scope ends expects them.
    pub scope: usize,
    /// The position of the last use that has been described.
    position: usize,
    /// The variables that hold the sum of the effects in some pairs.
    sums: Vec<(Vec<usize>, Ident)>,
    mentions: Mentions,
}

impl<'a> Describer<'a> {
    fn new(uses: &'a Uses, lengths: Option<&'a Lengths<'a>>) -> Self {
        Self {
            is_checked: false,
            is_by_outcome: false,
            exits: Vec::new(),
            count: 0,
            is_in_loop: false,
            uses,
            lengths,
            situation: Situation {
                is_empty: true,
                ..Situation::default()
            },
            pairs: 0,
            outcomes: 0,
            versions: 0,
            branch: 0,
            scope: 0,
            position: 0,
            sums: Vec::new(),
            mentions: Mentions::default(),
        }
    }

    /// Where the outcome of a result matters next.
    pub fn next_use(&self, result: usize) -> Option<usize> {
        let mut uses = self.uses.get(&result)?.iter();
        uses.find(|position| **position > self.position).copied()
    }

    /// Returns a number for a new pair.
    pub fn pair(&mut self) -> usize {
        self.pairs += 1;
        self.pairs - 1
    }

    /// Returns a number for a new outcome.
    pub fn outcome(&mut self) -> usize {
        self.outcomes += 1;
        self.outcomes - 1
    }

    /// Records that the current state is a new one.
    pub fn change(&mut self, is_empty: bool) {
        self.versions += 1;
        self.situation.version = self.versions;
        self.situation.is_empty = is_empty;
    }

    /// The current situation, if only the current state is a new one.
    fn changed(&mut self, situation: Situation) -> Situation {
        self.versions += 1;
        Situation {
            version: self.versions,
            is_empty: false,
            ..situation
        }
    }

    /// Whether the variables of an earlier place, whose state had this version, are still right here.
    const fn is_unchanged(&self, version: usize) -> bool {
        self.situation.is_unreachable || self.situation.version == version
    }

    /// Describes something that does not happen on every way to the place that follows.
    fn within_branch<T>(&mut self, describe: impl FnOnce(&mut Self) -> T) -> T {
        let branch = std::mem::replace(&mut self.branch, self.pairs);
        let value = describe(self);
        self.branch = branch;
        value
    }

    /// Describes something that ends at a place which expects all pairs that exist now.
    fn within_scope<T>(&mut self, describe: impl FnOnce(&mut Self) -> T) -> T {
        let scope = std::mem::replace(&mut self.scope, self.pairs);
        let value = self.within_branch(describe);
        self.scope = scope;
        value
    }

    /// Adds pairs to the current state.
    pub fn include(&mut self, pairs: &[usize]) -> TokenStream {
        let Some(total) = self.situation.sum(pairs.iter().copied()) else {
            return TokenStream::new();
        };
        self.situation.pairs.retain(|pair, _| !pairs.contains(pair));
        self.change(false);
        let state = state();
        quote!(let #state = #total;)
    }

    /// Describes steps as statements. Those that are never reached are left out.
    fn steps(&mut self, steps: &Steps) -> TokenStream {
        let mut text = TokenStream::new();
        let sums = self.sums.len();
        for step in steps {
            if self.situation.is_unreachable {
                break;
            }
            text.extend(self.step(step));
        }
        self.sums.truncate(sums);
        text
    }

    /// The pairs whose outcome is not known, without those of a certain one.
    fn open_pairs(&self, except: Option<usize>) -> Vec<usize> {
        let Situation { pairs, known, .. } = &self.situation;
        let is_open = |outcome| !known.contains_key(outcome) && except != Some(*outcome);
        let pairs = pairs.iter().filter(|(_, outcome)| is_open(outcome));
        pairs.map(|(pair, _)| *pair).collect()
    }

    /// Declares the sum of the effects in pairs whose outcome is not known, as statements.
    ///
    /// Every check adds up all pairs that are open at its place. Usually, these are the ones of the last
    /// check and another one, or all but the first one. So the first check that leaves out a pair
    /// declares the sums for the following ones, too. Without that, the size of the description would
    /// grow with the square of the number of results.
    fn prepare(&mut self, pairs: &[usize]) -> TokenStream {
        if !self.is_checked || pairs.is_empty() || self.prepared(pairs).is_some() {
            return TokenStream::new();
        }
        let mut groups = self.situation.groups(pairs.iter().copied());
        let last = groups.last().cloned().unwrap_or_default();
        let others: Vec<_> = pairs
            .iter()
            .filter(|pair| !last.contains(pair))
            .copied()
            .collect();
        let mut text = TokenStream::new();
        let mut sum = self.prepared(&others).cloned();
        let mut included = Vec::new();
        if sum.is_some() {
            groups = vec![last];
            included = others;
        }
        for group in groups.into_iter().rev() {
            let effects = self.situation.effects(group.iter().copied());
            let effects = add(sum
                .map(ToTokens::into_token_stream)
                .into_iter()
                .chain(effects));
            let variable = variable(&format!("sum{}", self.count));
            self.count += 1;
            text.extend(quote!(let #variable = #effects;));
            included.extend(group);
            included.sort_unstable();
            self.sums.push((included.clone(), variable.clone()));
            sum = Some(variable);
        }
        text
    }

    /// The variable with the sum of the effects in these pairs.
    fn prepared(&self, pairs: &[usize]) -> Option<&Ident> {
        let mut sums = self.sums.iter().rev();
        let sum = sums.find(|(others, _)| others == pairs);
        sum.map(|(_, variable)| variable)
    }

    /// Declares the sums that the branches after an inspection need.
    fn prepare_branches(&mut self, kind: &Kind) -> TokenStream {
        let (Kind::If(condition, ..) | Kind::Select(condition, _)) = kind else {
            return TokenStream::new();
        };
        let link = condition
            .stored()
            .and_then(|result| self.situation.results.get(&result));
        let Some(link) = link.copied() else {
            return TokenStream::new();
        };
        let is_checked = |kind: &Kind| {
            matches!(
                kind,
                Kind::CanEnd(..) | Kind::Perform { .. } | Kind::Store { .. }
            )
        };
        if !kind.any(is_checked) {
            return TokenStream::new();
        }
        self.prepare(&self.open_pairs(Some(link.outcome)))
    }

    fn step(&mut self, step: &Step) -> TokenStream {
        let Step { conditions, kind } = step;
        let state = state();
        match kind {
            Kind::Perform { slot, place } => {
                self.perform(slot, *place, None).statements(conditions)
            }
            Kind::CanEnd(ending, place) => {
                let functions: &[_] = match ending {
                    _ if !self.is_checked => &[],
                    _ if !self.is_by_outcome => &["can_end"],
                    Ending::Success => &["can_succeed"],
                    Ending::Failure => &["can_fail"],
                    Ending::Either => &["can_succeed", "can_fail"],
                };
                let checks = functions.iter().map(|function| {
                    let check = self.check(*place, function, None, None);
                    quote!(#(#conditions)* #check;)
                });
                checks.collect()
            }
            Kind::Jump(jump) => {
                let exits = self.leave(jump).into_iter().map(|(slot, target)| {
                    let settlement = settle(&self.situation, &target);
                    let leave = quote!(::efekt::__private::leave(#state, #slot));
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
            Kind::Require { slice, length } if self.reaches(*slice, *length) != Some(false) => {
                TokenStream::new()
            }
            Kind::Diverge | Kind::Require { .. } => {
                self.change(false);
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
                self.situation.results.remove(result);
                self.perform(slot, *place, None).statements(conditions)
            }
            Kind::Learn(result, outcome) => {
                self.situation.results.remove(result);
                if let Some(is_success) = outcome.filter(|_| conditions.is_empty()) {
                    let outcome = self.outcome();
                    self.situation.results.insert(*result, Link::new(outcome));
                    self.situation.known.insert(outcome, is_success);
                }
                TokenStream::new()
            }
            Kind::Copy { from, to, position } => {
                self.position = self.position.max(*position);
                self.situation.results.remove(to);
                let link = self.situation.results.get(from).copied();
                if let Some(link) = link.filter(|_| conditions.is_empty()) {
                    self.situation.results.insert(*to, link);
                }
                TokenStream::new()
            }
            Kind::Forget(results) => self.forget(results),
            _ if conditions.is_empty() => {
                let sums = self.prepare_branches(kind);
                let first = self.pairs;
                let next = self.expression(kind);
                let variables = self.situation.variables(first);
                quote!(#sums let #variables = #next;)
            }
            _ => self.conditional(kind, conditions),
        }
    }

    /// Describes a step that not every compilation contains.
    fn conditional(&mut self, kind: &Kind, conditions: &[Attribute]) -> TokenStream {
        let state = state();
        let (situation, first) = (self.situation.clone(), self.pairs);
        let next = self.within_scope(|describer| describer.expression(kind));
        let variables = self.situation.variables(first);
        let end = settle(&self.situation, &situation);
        self.situation = self.changed(situation);
        let next = if end.is_empty() {
            next
        } else {
            quote!({ let #variables = #next; #end #state })
        };
        quote!(#(#conditions)* let #state = #next;)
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
            Kind::Loop(iteration) if self.count(iteration).is_none() => state().into_token_stream(),
            Kind::Loop(iteration) if iteration.only_performs() => {
                let mut operations = Vec::new();
                self.perform_each(iteration, None, &mut operations);
                if let [Operation { next, check: None }] = &*operations {
                    return next.clone();
                }
                let state = state();
                let operations = operations.iter().map(|operation| operation.statements(&[]));
                quote!({ #(#operations)* #state })
            }
            Kind::Loop(iteration) if !self.is_checked || self.is_in_loop => self.repeat(iteration),
            Kind::Loop(iteration) => {
                let (start, fresh) = (start(), fresh(&state().into_token_stream()));
                let mut iterations = TokenStream::new();
                self.describe_iterations(kind, &mut iterations);
                self.is_in_loop = true;
                let description = self.repeat(iteration);
                self.is_in_loop = false;
                quote!({
                    let #start = #fresh;
                    #iterations
                    #description
                })
            }
            _ => unreachable!("this step has no value"),
        }
    }

    /// Whether a slice has at least this number of elements, if that is certain.
    fn reaches(&self, slice: usize, length: u64) -> Option<bool> {
        self.lengths?.case.reaches(slice, length)
    }

    /// The number of iterations of a loop, or nothing if it never runs its body.
    fn count(&self, iteration: &Loop) -> Option<TokenStream> {
        let Head::For { slot, window } = &iteration.head else {
            return Some(quote!(::efekt::__private::UNKNOWN));
        };
        match (slot, window.zip(self.lengths)) {
            (Some(slot), Some((window, Lengths { case, symbols, .. }))) => {
                Some(case.selection(window.size, slot, symbols))
            }
            (Some(slot), None) => Some(slot.to_token_stream()),
            (None, Some((window, Lengths { case, symbols, .. }))) => {
                case.iterations(&window, symbols)
            }
            (None, None) => Some(quote!(::efekt::__private::UNKNOWN)),
        }
    }

    /// The slot for another mention of an operation.
    ///
    /// The grade of a call depends on the lengths of its arguments. They have other numbers in each case.
    fn slot(&mut self, slot: &Ident) -> TokenStream {
        let mention = self.mentions.add(slot).into_token_stream();
        let Some(Lengths {
            case,
            symbols,
            calls,
        }) = self.lengths
        else {
            return mention;
        };
        let Some(arguments) = calls.get(&slot.to_string()) else {
            return mention;
        };
        let lengths = arguments.iter().rfold(quote!(()), |rest, size| {
            let length = case.argument(*size, symbols);
            quote!((#length, #rest))
        });
        quote!(::efekt::__private::applied::<#lengths, _, _>(#mention))
    }

    /// Describes an operation.
    ///
    /// `counts` are the numbers of iterations if the operation is repeated.
    fn perform(&mut self, slot: &Ident, place: Place, counts: Option<&TokenStream>) -> Operation {
        let slot = self.slot(slot);
        let is_simple = self.is_checked && self.situation.pairs.is_empty();
        let function = match (is_simple, counts) {
            (true, None) => "spend",
            (true, Some(_)) => "spend_each",
            (false, None) => "after",
            (false, Some(_)) => "after_each",
        };
        let next = place.call(function, &state(), counts, Some(&slot));
        self.change(false);
        let needs_check = self.is_checked && !is_simple;
        let check = needs_check.then(|| self.check(place, "within_budget", None, Some(&slot)));
        Operation { next, check }
    }

    /// Describes the operations of a loop that does nothing else, each with its number of iterations.
    ///
    /// The last one of them for a label counts as often as all iterations together, so there is no need to
    /// look at the other iterations.
    fn perform_each(
        &mut self,
        iteration: &Loop,
        outer: Option<&TokenStream>,
        operations: &mut Vec<Operation>,
    ) {
        let Some(count) = self.count(iteration) else {
            return;
        };
        let counts = outer.map_or_else(|| count.clone(), |outer| quote!((#outer, #count)));
        for Step { kind, .. } in &iteration.body {
            match kind {
                Kind::Perform { slot, place } => {
                    operations.push(self.perform(slot, *place, Some(&counts)));
                }
                Kind::Loop(inner) => self.perform_each(inner, Some(&counts), operations),
                _ => unreachable!("such a loop only performs operations"),
            }
        }
    }

    /// Describes an operation whose outcome matters only later.
    ///
    /// The current state becomes a part of the new pair, so that whoever learns the outcome right after
    /// the operation has nothing to add.
    fn store(&mut self, result: usize, slot: &Ident, place: Place) -> TokenStream {
        let sums = self.prepare(&self.open_pairs(None));
        let state = state();
        let fresh = fresh(&state.to_token_stream());
        let reset = (!self.situation.is_empty).then(|| quote!(let #state = #fresh;));
        let (pair, outcome) = (self.pair(), self.outcome());
        let (success, failure) = (side(pair, true), side(pair, false));
        let (outcomes, checks) = self.outcomes(slot, place, [&success, &failure]);
        self.situation.results.insert(result, Link::new(outcome));
        self.situation.pairs.insert(pair, outcome);
        self.change(true);
        quote! {
            #sums
            let (#success, #failure) = #outcomes;
            #checks
            #reset
        }
    }

    /// The states after both outcomes of an operation, and statements that compare them with the
    /// contract unless the call already does that.
    fn outcomes(
        &mut self,
        slot: &Ident,
        place: Place,
        sides: [&Ident; 2],
    ) -> (TokenStream, Option<TokenStream>) {
        let (state, slot) = (state(), self.slot(slot));
        if self.is_checked && self.situation.pairs.is_empty() {
            let outcomes = place.call("attempt", &state, None, Some(&slot));
            return (outcomes, None);
        }
        let checks = self.is_checked.then(|| {
            let check = |state| self.check(place, "within_budget", Some(state), Some(&slot));
            let checks = sides.map(check);
            quote!(#(#checks;)*)
        });
        let outcomes = place.call("outcomes", &state, None, Some(&slot));
        (outcomes, checks)
    }

    /// Compares what has happened so far with the contract. If there is another state, it is compared
    /// instead of the current one.
    fn check(
        &self,
        place: Place,
        function: &str,
        other: Option<&Ident>,
        slot: Option<&TokenStream>,
    ) -> TokenStream {
        let state = state();
        let open = self.open_pairs(None);
        let known = self.situation.pairs.keys().copied();
        let known = known.filter(|pair| !open.contains(pair));
        let known = self.situation.effects(known);
        let open = match self.prepared(&open) {
            Some(sum) => vec![sum.to_token_stream()],
            None => self.situation.effects(open),
        };
        let start = other.unwrap_or(&state);
        let start = (other.is_some() || !self.situation.is_empty).then(|| start.to_token_stream());
        let total = add(start.into_iter().chain(known).chain(open));
        let total = total.unwrap_or_else(|| state.to_token_stream());
        if let Ok(variable) = syn::parse2::<Ident>(total.clone()) {
            return place.call(function, &variable, None, slot);
        }
        let check = place.call(function, &state, None, slot);
        quote!({ let #state = #total; #check })
    }

    /// Adds the effects of pairs to the current state if no result has their outcome any more.
    fn forget(&mut self, results: &[usize]) -> TokenStream {
        let Situation {
            results: others,
            pairs,
            ..
        } = &mut self.situation;
        others.retain(|result, _| !results.contains(result));
        let pairs = pairs.range(self.branch..);
        let pairs =
            pairs.filter(|(_, outcome)| !others.values().any(|link| link.outcome == **outcome));
        let pairs: Vec<_> = pairs.map(|(pair, _)| *pair).collect();
        self.include(&pairs)
    }

    /// Describes one of several ways to the same place.
    fn edge(
        &mut self,
        conditions: &[Attribute],
        situation: Situation,
        enter: TokenStream,
        steps: &Steps,
    ) -> Edge {
        self.situation = situation;
        let text = self.within_branch(|describer| describer.steps(steps));
        Edge {
            conditions: conditions.to_vec(),
            enter,
            text,
            situation: std::mem::take(&mut self.situation),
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
            let (value, situation) = self.part(&decision, outcomes, first);
            let enter = declare(&situation, first, value.as_ref());
            self.edge(&branch.conditions, situation, enter, &branch.steps)
        });
        let edges = edges.collect();
        let joined = self.join(edges, first, inner);
        let text = decision.text.map(|text| quote!(let (#yes, #no) = #text;));
        quote!({ #text #joined })
    }

    /// The variables after some of the outcomes of a condition, whose own ones are in `yes` and `no`.
    ///
    /// Returns nothing for the variables if the current ones are right.
    fn part(
        &mut self,
        decision: &Decision,
        outcomes: [bool; 2],
        first: usize,
    ) -> (Option<TokenStream>, Situation) {
        let Decision { text, yes, no } = decision;
        let is_same = text.is_none();
        let value = |variable: &str| (!is_same).then(|| self::variable(variable).to_token_stream());
        match outcomes {
            [true, false] => (value("yes"), yes.clone()),
            [false, true] => (value("no"), no.clone()),
            [false, false] => (None, Situation::unreachable()),
            [true, true] => {
                let inner = self.pairs;
                let edges = [("yes", yes), ("no", no)].map(|(name, situation)| Edge {
                    conditions: Vec::new(),
                    enter: declare(situation, first, value(name).as_ref()),
                    text: TokenStream::new(),
                    situation: situation.clone(),
                });
                let version = if yes.is_unreachable { no } else { yes }.version;
                let joined =
                    self.within_branch(|describer| describer.join(edges.into(), first, inner));
                let is_same = is_same && self.is_unchanged(version);
                let situation = std::mem::take(&mut self.situation);
                ((!is_same).then(|| quote!({ #joined })), situation)
            }
        }
    }

    /// Describes a condition and what follows if it is true or false.
    fn decide(&mut self, condition: &Condition, then: &Steps, otherwise: &Steps) -> TokenStream {
        let no = variable("no");
        if let Condition::Succeeds { slot, place } = condition
            && !self.is_checked
            && then.is_empty()
            && only_ends(otherwise)
        {
            self.change(false);
            let (outcomes, _) = self.outcomes(slot, *place, [&no, &no]);
            return quote!((#outcomes).0);
        }
        let first = self.pairs;
        let decision = self.condition(condition);
        let inner = self.pairs;
        let variables = decision.yes.variables(first);
        let text = decision
            .text
            .map(|text| quote!(let (#variables, #no) = #text;));
        let value = text.is_some().then(|| no.to_token_stream());
        let enter = declare(&decision.no, first, value.as_ref());
        let then = self.edge(&[], decision.yes, TokenStream::new(), then);
        let otherwise = self.edge(&[], decision.no, enter, otherwise);
        let joined = self.join(vec![then, otherwise], first, inner);
        quote!({ #text #joined })
    }

    /// Describes both orders of two parts.
    fn any_order(&mut self, left: &Steps, right: &Steps) -> TokenStream {
        let state = state();
        let situation = self.situation.clone();
        let mut is_reachable = false;
        let orders = [(left, right), (right, left)].map(|(first, second)| {
            self.situation = situation.clone();
            let steps = self.within_scope(|describer| {
                let (first, second) = (describer.steps(first), describer.steps(second));
                quote!(#first #second)
            });
            is_reachable |= !self.situation.is_unreachable;
            let end = settle(&self.situation, &situation);
            quote!({ #steps #end #state })
        });
        self.situation = self.changed(situation);
        self.situation.is_unreachable = !is_reachable;
        quote!(::efekt::__private::either(#(#orders),*))
    }

    /// Describes a block with a label.
    fn block(&mut self, scope: usize, steps: &Steps) -> TokenStream {
        let state = state();
        let first = self.pairs;
        let target = self.situation.clone();
        self.exits.push(Exits {
            scope,
            target: target.clone(),
            breaks: Some(Vec::new()),
            continues: None,
        });
        let steps = self.within_scope(|describer| describer.steps(steps));
        let breaks = self.exits.pop().and_then(|exits| exits.breaks);
        if breaks.as_ref().is_none_or(Vec::is_empty) {
            let variables = self.situation.variables(first);
            return quote!({ #steps #variables });
        }
        let end = settle(&self.situation, &target);
        self.situation = self.changed(target);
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

    /// Describes the states in which a condition is true and false. One that is never evaluated is left
    /// out, like the steps of such a place.
    fn condition(&mut self, condition: &Condition) -> Decision {
        if self.situation.is_unreachable {
            return Decision {
                text: None,
                yes: Situation::unreachable(),
                no: Situation::unreachable(),
            };
        }
        let version = self.situation.version;
        let decision = self.decision(condition);
        let is_same = |side: &Situation| side.is_unreachable || side.version == version;
        debug_assert!(
            decision.text.is_some() || is_same(&decision.yes) && is_same(&decision.no),
            "the state must not change without a statement that says so",
        );
        decision
    }

    fn decision(&mut self, condition: &Condition) -> Decision {
        let (yes, no) = (variable("yes"), variable("no"));
        let first = self.pairs;
        match condition {
            Condition::Evaluate(steps) => {
                let steps = self.steps(steps);
                let situation = std::mem::take(&mut self.situation);
                let variables = situation.variables(first);
                Decision {
                    text: (!steps.is_empty()).then(|| quote!({ #steps (#variables, #variables) })),
                    yes: situation.clone(),
                    no: situation,
                }
            }
            Condition::Known(is_true) => self.known(*is_true),
            Condition::Reaches { slice, length } => match self.reaches(*slice, *length) {
                Some(is_true) => self.known(is_true),
                None => self.decision(&Condition::unknown()),
            },
            Condition::Not(condition) => {
                let Decision {
                    text,
                    yes: is_true,
                    no: is_false,
                } = self.condition(condition);
                Decision {
                    text: text.map(|text| quote!({ let (#yes, #no) = #text; (#no, #yes) })),
                    yes: is_false,
                    no: is_true,
                }
            }
            Condition::And(left, right) => self.chain(left, right, true),
            Condition::Or(left, right) => self.chain(left, right, false),
            Condition::After(steps, condition) => {
                let steps = self.steps(steps);
                let inner = self.pairs;
                let decision = self.condition(condition);
                let is_true = repack(&yes, &decision, true, inner, first);
                let is_false = repack(&no, &decision, false, inner, first);
                let text = decision.text.map(|text| quote!(let (#yes, #no) = #text;));
                Decision {
                    text: (text.is_some() || !steps.is_empty())
                        .then(|| quote!({ #steps #text (#is_true, #is_false) })),
                    ..decision
                }
            }
            Condition::Succeeds { slot, place } => {
                let (outcomes, checks) = self.outcomes(slot, *place, [&yes, &no]);
                let text = match checks {
                    None => outcomes,
                    Some(checks) => quote!({
                        let (#yes, #no) = #outcomes;
                        #checks
                        (#yes, #no)
                    }),
                };
                let situation = std::mem::take(&mut self.situation);
                Decision {
                    text: Some(text),
                    yes: self.changed(situation.clone()),
                    no: self.changed(situation),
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
            } => self.outcome_of(*success, *failure, steps),
            Condition::Matches(condition, reach) => {
                let decision = self.condition(condition);
                let Reach { success, failure } = reach;
                let matched = [success, failure].map(|extent| *extent != Extent::Nothing);
                let others = [success, failure].map(|extent| *extent != Extent::Everything);
                let (is_true, matching) = self.part(&decision, matched, first);
                let (is_false, other) = self.part(&decision, others, first);
                let text = decision.text.map(|text| quote!(let (#yes, #no) = #text;));
                let is_same = text.is_none() && is_true.is_none() && is_false.is_none();
                let current = |situation: &Situation| {
                    if situation.is_unreachable {
                        quote!(::efekt::__private::unreachable())
                    } else {
                        situation.variables(first)
                    }
                };
                let is_true = is_true.unwrap_or_else(|| current(&matching));
                let is_false = is_false.unwrap_or_else(|| current(&other));
                Decision {
                    text: (!is_same).then(|| quote!({ #text (#is_true, #is_false) })),
                    yes: matching,
                    no: other,
                }
            }
        }
    }

    /// Describes two conditions, of which the second one is evaluated only if the first one has a
    /// certain value. Then the whole condition has the value of the second one, and the other value
    /// otherwise.
    fn chain(&mut self, left: &Condition, right: &Condition, is_and: bool) -> Decision {
        let names = [variable("yes"), variable("no")];
        let [continued, ended] = if is_and { [0, 1] } else { [1, 0] };
        let side = |decision: &Decision, index: usize| {
            let sides = [&decision.yes, &decision.no];
            sides[index].clone()
        };
        let (first, version) = (self.pairs, self.situation.version);
        let left = self.condition(left);
        let inner = self.pairs;
        self.situation = side(&left, continued);
        let right = self.within_branch(|describer| describer.condition(right));

        let mut patterns = names.clone().map(ToTokens::into_token_stream);
        patterns[continued] = side(&left, continued).variables(first);
        let [yes, no] = patterns;
        let before = left
            .text
            .as_ref()
            .map(|text| quote!(let (#yes, #no) = #text;));
        let other = variable("other");
        let mut patterns = names.clone();
        patterns[ended] = other.clone();
        let [yes, no] = patterns;
        let after = right
            .text
            .as_ref()
            .map(|text| quote!(let (#yes, #no) = #text;));

        let last = repack(&names[continued], &right, is_and, inner, first);
        let last = if side(&right, continued).is_unreachable && right.text.is_none() {
            quote!(::efekt::__private::unreachable())
        } else {
            last
        };
        let edges = [
            (side(&left, ended), first, left.text.as_ref(), &names[ended]),
            (side(&right, ended), inner, right.text.as_ref(), &other),
        ];
        let edges = edges.map(|(situation, first, text, name)| Edge {
            conditions: Vec::new(),
            enter: text.map_or_else(TokenStream::new, |_| enter(&situation, first, name)),
            text: TokenStream::new(),
            situation,
        });
        let joined = self.within_branch(|describer| describer.join(edges.into(), first, inner));
        let is_same = left.text.is_none() && right.text.is_none() && self.is_unchanged(version);
        let situation = std::mem::take(&mut self.situation);
        let mut values = [last, quote!({ #joined })];
        let mut sides = [side(&right, continued), situation];
        if !is_and {
            values.reverse();
            sides.reverse();
        }
        let [is_true, is_false] = values;
        let [yes, no] = sides;
        Decision {
            text: (!is_same).then(|| quote!({ #before #after (#is_true, #is_false) })),
            yes,
            no,
        }
    }

    /// Describes steps that leave one scope with a success, and another one with an error.
    fn outcome_of(&mut self, success: usize, failure: usize, steps: &Steps) -> Decision {
        let state = state();
        let target = self.situation.clone();
        for scope in [success, failure] {
            self.exits.push(Exits {
                scope,
                target: target.clone(),
                breaks: Some(Vec::new()),
                continues: None,
            });
        }
        let steps = self.within_scope(|describer| describer.steps(steps));
        let unreachable = quote!(let #state = ::efekt::__private::unreachable(););
        let mut arrive = || {
            let breaks = self.exits.pop().and_then(|exits| exits.breaks);
            let situation = if breaks.as_ref().is_none_or(Vec::is_empty) {
                Situation::unreachable()
            } else {
                self.changed(target.clone())
            };
            let (slots, arrivals) = arrive(breaks);
            (slots, quote!({ #unreachable #arrivals #state }), situation)
        };
        let (failure_slots, failures, no) = arrive();
        let (success_slots, successes, yes) = arrive();
        Decision {
            text: Some(quote!({
                #success_slots
                #failure_slots
                { #steps }
                (#successes, #failures)
            })),
            yes,
            no,
        }
    }

    /// Describes a condition that always has the same result.
    fn known(&mut self, is_true: bool) -> Decision {
        let mut sides = [
            std::mem::take(&mut self.situation),
            Situation::unreachable(),
        ];
        if !is_true {
            sides.reverse();
        }
        let [yes, no] = sides;
        Decision {
            text: None,
            yes,
            no,
        }
    }

    /// Describes whether a stored result is a success. This itself has no effect.
    fn inspect(&mut self, result: usize) -> Decision {
        let link = self.situation.results.get(&result).copied();
        let link = link.unwrap_or_else(|| Link::new(self.outcome()));
        if let View::Known(is_success) = self.situation.view(link) {
            return self.known(is_success);
        }
        self.situation.results.insert(result, link);
        let situation = std::mem::take(&mut self.situation);
        Decision {
            text: None,
            yes: situation.with(result, true),
            no: situation.with(result, false),
        }
    }

    /// Describes a single iteration of a loop and of every loop in it, beginning with the inner ones.
    ///
    /// Their variables have other numbers than those around the loop. So a mistake in the description
    /// of an iteration cannot make it use the effects of something outside.
    fn describe_iterations(&mut self, kind: &Kind, text: &mut TokenStream) {
        if let Kind::Loop(iteration) = kind
            && (iteration.only_performs() || self.count(iteration).is_none())
        {
            return;
        }
        for Step { kind, .. } in kind.parts().into_iter().flatten() {
            self.describe_iterations(kind, text);
        }
        if let Kind::Loop(iteration) = kind {
            let mut describer = Self {
                pairs: self.pairs,
                count: self.count,
                mentions: std::mem::take(&mut self.mentions),
                ..Self::new(self.uses, self.lengths)
            };
            text.extend(describer.iteration(iteration));
            self.mentions = describer.mentions;
        }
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
            text.map(|text| quote!(let (#variables, _) = #text;))
        } else {
            None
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
    fn repeat(&mut self, iteration: &Loop) -> TokenStream {
        let Loop {
            scope, head, body, ..
        } = iteration;
        let situation = self.situation.clone();
        self.exits.push(Exits {
            scope: *scope,
            target: situation.clone(),
            breaks: Some(Vec::new()),
            continues: None,
        });
        let (branch, outer) = (self.branch, self.scope);
        (self.branch, self.scope) = (self.pairs, self.pairs);
        self.change(false);
        let (state, after) = (state(), variable("after"));
        let count = self.count(iteration);
        let iteration = name_of_iteration(*scope);
        let unreachable = quote!(::efekt::__private::unreachable());
        let (head, end, is_endless) = match head {
            Head::For { .. } => (TokenStream::new(), after.to_token_stream(), false),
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
                let text = text.unwrap_or_else(|| quote!((#state, #state)));
                let head = quote!(let (#variables, #after) = #text;);
                (head, end, no.is_unreachable)
            }
            Head::Loop => (TokenStream::new(), unreachable, true),
        };
        let is_jump = |kind: &Kind| matches!(kind, Kind::Jump(_));
        let body = (self.is_checked || any(body, is_jump)).then(|| self.steps(body));
        (self.branch, self.scope) = (branch, outer);
        let breaks = self.exits.pop().and_then(|exits| exits.breaks);
        self.situation = self.changed(situation);
        self.situation.is_unreachable = is_endless && breaks.as_ref().is_none_or(Vec::is_empty);
        let (slots, arrivals) = arrive(breaks);
        quote!({
            #slots
            let (#state, #after) = ::efekt::__private::repeat(#state, #iteration, #count);
            #head
            { #body }
            let #state = #end;
            #arrivals
            #state
        })
    }
}

/// Declares the variables of a situation, unless there is no value because the current ones are right.
fn declare(situation: &Situation, first: usize, value: Option<&TokenStream>) -> TokenStream {
    let Some(value) = value.filter(|_| !situation.is_unreachable) else {
        return TokenStream::new();
    };
    let variables = situation.variables(first);
    quote!(let #variables = #value;)
}

/// Turns one side of an inner decision into a value for an outer scope, which can contain more pairs.
fn repack(
    variable: &Ident,
    decision: &Decision,
    is_true: bool,
    inner: usize,
    outer: usize,
) -> TokenStream {
    let situation = if is_true { &decision.yes } else { &decision.no };
    let after = situation.variables(outer);
    if decision.text.is_none() {
        return after;
    }
    if !situation.has_pairs(outer..inner) {
        return variable.to_token_stream();
    }
    let before = situation.variables(inner);
    quote!({ let #before = #variable; #after })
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
                #state,
                ::efekt::__private::arrive(#slot),
            );
        };
        (declaration, arrival)
    });
    descriptions.unzip()
}
