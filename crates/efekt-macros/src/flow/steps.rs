//! What a function does, as far as its contract is concerned, and how to describe that to the compiler.
//!
//! The description consists of calls of the functions in `efekt::__private`. Their types are the
//! states in which the function can be. A loop is described twice: first a single iteration on its
//! own, which begins without any effect, and then the loop itself, which begins with the effects of
//! all iterations that can come before. For a loop within other loops, the first description is
//! enough for all of them, so that the size of the description grows with the square of the depth at
//! most.

use proc_macro2::{Ident, Span, TokenStream};
use quote::quote;
use syn::Attribute;

use super::Place;
use crate::grade::Grade;
use crate::names;

/// What happens one after the other.
pub type Steps = Vec<Step>;

#[derive(Clone)]
pub struct Step {
    /// The `#[cfg]` attributes of the step, in addition to those of the steps around it.
    pub conditions: Vec<Attribute>,
    pub kind: Kind,
}

#[derive(Clone)]
pub enum Kind {
    /// An operation is awaited, whose grade is the type of the slot.
    Perform {
        slot: Ident,
        place: Place,
    },
    /// The function can end here.
    CanEnd(Ending, Place),
    /// The code that follows does not run.
    Diverge,
    /// Something leaves these scopes, or begins the next iteration of these loops.
    Jump(Jump),
    /// These steps end the function or leave a scope, or have no effect.
    Aside(Steps),
    /// One of these happens.
    Either(Vec<Branch>),
    /// Both of these happen, but only the compiler knows which one comes first.
    AnyOrder(Steps, Steps),
    /// The condition decides which of the steps follow.
    If(Condition, Steps, Steps),
    /// The outcome of an operation decides which of the branches can follow.
    Select(Condition, Vec<(Reach, Branch)>),
    /// A block that a `break` can leave.
    Block {
        scope: usize,
        steps: Steps,
    },
    Loop(Loop),
}

/// What a function returns.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Ending {
    Success,
    Failure,
    /// Nobody knows whether it is an error.
    Either,
}

/// How much of something a pattern matches.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Extent {
    Nothing,
    /// Something, but nobody knows how much.
    Something,
    Everything,
}

/// Which outcomes a pattern matches.
#[derive(Clone, Copy)]
pub struct Reach {
    pub success: Extent,
    pub failure: Extent,
}

impl Reach {
    pub const NOTHING: Self = Self::same(Extent::Nothing);
    pub const UNKNOWN: Self = Self::same(Extent::Something);
    pub const EVERYTHING: Self = Self::same(Extent::Everything);

    const fn same(extent: Extent) -> Self {
        Self {
            success: extent,
            failure: extent,
        }
    }

    /// Combines each outcome with that of another pattern.
    pub fn with(self, other: Self, combine: fn(Extent, Extent) -> Extent) -> Self {
        Self {
            success: combine(self.success, other.success),
            failure: combine(self.failure, other.failure),
        }
    }

    /// Whether both outcomes are possible if the pattern matches.
    pub fn has_both(self) -> bool {
        self.success != Extent::Nothing && self.failure != Extent::Nothing
    }
}

#[derive(Clone)]
pub struct Jump {
    /// Every scope whose label has the right name.
    pub scopes: Vec<usize>,
    pub is_continue: bool,
    /// All `#[cfg]` attributes that apply here.
    pub conditions: Vec<Attribute>,
}

#[derive(Clone)]
pub struct Branch {
    pub conditions: Vec<Attribute>,
    pub steps: Steps,
}

#[derive(Clone)]
pub struct Loop {
    pub scope: usize,
    pub head: Head,
    pub body: Steps,
    /// All `#[cfg]` attributes that apply here.
    pub conditions: Vec<Attribute>,
}

/// What decides whether another iteration follows.
#[derive(Clone)]
pub enum Head {
    /// A `for`, with the slot of the number of iterations if it is known.
    For(Option<Ident>),
    While(Condition),
    Loop,
}

/// An expression whose value is a `bool`.
#[derive(Clone)]
pub enum Condition {
    /// Nothing is known about the value.
    Evaluate(Steps),
    Known(bool),
    Not(Box<Self>),
    And(Box<Self>, Box<Self>),
    Or(Box<Self>, Box<Self>),
    /// The steps precede the condition.
    After(Steps, Box<Self>),
    /// Whether an operation succeeds, whose grade is the type of the slot.
    Succeeds {
        slot: Ident,
        place: Place,
    },
    /// Whether a `Result` is a success. The steps leave one of two scopes, or something else.
    Outcome {
        success: usize,
        failure: usize,
        steps: Steps,
    },
    /// Whether a pattern matches a `Result`, for which the condition tells whether it is a success.
    Matches(Box<Self>, Reach),
}

impl Condition {
    /// A condition in which nothing happens.
    pub const fn unknown() -> Self {
        Self::Evaluate(Steps::new())
    }

    pub fn is_unknown(&self) -> bool {
        matches!(self, Self::Evaluate(steps) if steps.is_empty())
    }

    fn parts(&self) -> Vec<&Steps> {
        match self {
            Self::Evaluate(steps) | Self::Outcome { steps, .. } => vec![steps],
            Self::Known(_) | Self::Succeeds { .. } => Vec::new(),
            Self::Not(condition) | Self::Matches(condition, _) => condition.parts(),
            Self::After(steps, condition) => [steps].into_iter().chain(condition.parts()).collect(),
            Self::And(left, right) | Self::Or(left, right) => {
                left.parts().into_iter().chain(right.parts()).collect()
            }
        }
    }
}

impl Kind {
    /// The steps within this one.
    fn parts(&self) -> Vec<&Steps> {
        match self {
            Self::Perform { .. } | Self::CanEnd(..) | Self::Diverge | Self::Jump(_) => Vec::new(),
            Self::Aside(steps) | Self::Block { steps, .. } => vec![steps],
            Self::Either(branches) => branches.iter().map(|branch| &branch.steps).collect(),
            Self::AnyOrder(left, right) => vec![left, right],
            Self::If(condition, then, otherwise) => {
                let parts = condition.parts().into_iter();
                parts.chain([then, otherwise]).collect()
            }
            Self::Select(condition, branches) => {
                let branches = branches.iter().map(|(_, branch)| &branch.steps);
                condition.parts().into_iter().chain(branches).collect()
            }
            Self::Loop(Loop { head, body, .. }) => match head {
                Head::While(condition) => condition.parts().into_iter().chain([body]).collect(),
                Head::For(_) | Head::Loop => vec![body],
            },
        }
    }

    fn any(&self, predicate: fn(&Self) -> bool) -> bool {
        predicate(self) || self.parts().into_iter().any(|steps| any(steps, predicate))
    }
}

fn any(steps: &Steps, predicate: fn(&Kind) -> bool) -> bool {
    steps.iter().any(|step| step.kind.any(predicate))
}

/// How deeply steps in any order are nested in each other.
pub fn orders(steps: &Steps) -> usize {
    let depth = |step: &Step| {
        let parts = step.kind.parts().into_iter().map(orders).max();
        parts.unwrap_or(0) + usize::from(matches!(step.kind, Kind::AnyOrder(..)))
    };
    steps.iter().map(depth).max().unwrap_or(0)
}

/// Whether it matters which of these steps come first.
///
/// It does if one of them might not complete, because the others are then skipped. That matters even
/// if the others have no effect, because they can be another way out of the function.
pub fn depend_on_order(left: &Steps, right: &Steps) -> bool {
    let is_exit = |kind: &Kind| match kind {
        Kind::CanEnd(..) | Kind::Diverge | Kind::Jump(_) => true,
        Kind::Either(branches) => branches.is_empty(),
        Kind::Select(_, branches) => branches.is_empty(),
        Kind::Loop(Loop { head, .. }) => !matches!(head, Head::For(_)),
        Kind::Perform { .. }
        | Kind::Aside(_)
        | Kind::AnyOrder(..)
        | Kind::If(..)
        | Kind::Block { .. } => false,
    };
    any(left, is_exit) && !right.is_empty() || any(right, is_exit) && !left.is_empty()
}

/// Describes the steps of a function that has a contract.
pub fn describe(steps: &Steps, contract: &Grade) -> TokenStream {
    let state = state();
    let mut describer = Describer {
        is_checked: true,
        is_by_outcome: contract.is_by_outcome(),
        ..Describer::default()
    };
    let checks = describer.steps(steps);
    quote! {
        let #state = ::efekt::__private::start::<#contract>();
        #checks
    }
}

/// Describes a single iteration of a loop and of every loop in it, beginning with the inner ones.
fn describe_iterations(kind: &Kind, text: &mut TokenStream) {
    for Step { kind, .. } in kind.parts().into_iter().flatten() {
        describe_iterations(kind, text);
    }
    if let Kind::Loop(iteration) = kind {
        text.extend(Describer::default().iteration(iteration));
    }
}

/// The variable that holds the current state.
fn state() -> Ident {
    variable("state")
}

/// The variable that holds the state in which a single iteration starts.
fn start() -> Ident {
    variable("start")
}

fn variable(name: &str) -> Ident {
    names::variable(name, Span::call_site())
}

/// The jumps that leave a scope or continue a loop, each with a slot for its state.
struct Exits {
    scope: usize,
    /// Nothing if the jumps do not matter for the current description.
    breaks: Option<Vec<Exit>>,
    continues: Option<Vec<Exit>>,
}

struct Exit {
    slot: Ident,
    conditions: Vec<Attribute>,
}

#[derive(Default)]
struct Describer {
    /// Whether the states are compared with the contract.
    is_checked: bool,
    /// Whether the contract makes a difference between a success and an error.
    is_by_outcome: bool,
    exits: Vec<Exits>,
    /// The number of slots.
    count: usize,
    /// Whether the iterations of the current loop have been described.
    is_in_loop: bool,
}

impl Describer {
    fn steps(&mut self, steps: &Steps) -> TokenStream {
        steps.iter().map(|step| self.step(step)).collect()
    }

    fn step(&mut self, step: &Step) -> TokenStream {
        let Step { conditions, kind } = step;
        let state = state();
        let next = match kind {
            Kind::Perform { slot, place } => {
                let next = place.call("after", &[&state, slot]);
                let next = quote!(#(#conditions)* let #state = #next;);
                let check = self.is_checked.then(|| {
                    let check = place.call("within_budget", &[&state, slot]);
                    quote!(#(#conditions)* #check;)
                });
                return quote!(#next #check);
            }
            Kind::CanEnd(ending, place) => {
                let functions: &[_] = match ending {
                    _ if !self.is_checked => &[],
                    _ if !self.is_by_outcome => &["can_end"],
                    Ending::Success => &["can_succeed"],
                    Ending::Failure => &["can_fail"],
                    Ending::Either => &["can_succeed", "can_fail"],
                };
                let check = |function: &&str| {
                    let check = place.call(function, &[&state]);
                    quote!(#(#conditions)* #check;)
                };
                return functions.iter().map(check).collect();
            }
            Kind::Jump(jump) => {
                let leave =
                    |slot| quote!(#(#conditions)* ::efekt::__private::leave(&#state, &#slot););
                return self.leave(jump).into_iter().map(leave).collect();
            }
            Kind::Aside(steps) => {
                let steps = self.steps(steps);
                return quote!(#(#conditions)* { #steps });
            }
            Kind::Diverge => quote!(::efekt::__private::unreachable()),
            Kind::Either(branches) => {
                let branches = branches.iter().map(|branch| (branch, None));
                self.join(branches)
            }
            Kind::Select(condition, branches) => {
                let (yes, no) = (variable("yes"), variable("no"));
                let condition = self.condition(condition);
                let branches = branches.iter().map(|(reach, branch)| {
                    let Reach { success, failure } = reach;
                    let before = part(*success != Extent::Nothing, *failure != Extent::Nothing);
                    (branch, Some(before))
                });
                let joined = self.join(branches);
                quote!({ let (#yes, #no) = #condition; #joined })
            }
            Kind::AnyOrder(left, right) => self.any_order(left, right),
            Kind::If(condition, then, otherwise) => self.decide(condition, then, otherwise),
            Kind::Block { scope, steps } => self.block(*scope, steps),
            Kind::Loop(iteration) if !self.is_checked || self.is_in_loop => self.repeat(iteration),
            Kind::Loop(iteration) => {
                let start = start();
                let mut iterations = TokenStream::new();
                describe_iterations(kind, &mut iterations);
                self.is_in_loop = true;
                let description = self.repeat(iteration);
                self.is_in_loop = false;
                quote!({
                    let #start = ::efekt::__private::fresh(&#state);
                    #iterations
                    #description
                })
            }
        };
        quote!(#(#conditions)* let #state = #next;)
    }

    /// Describes branches of which one runs, as an expression. A branch can start in another state.
    fn join<'a>(
        &mut self,
        branches: impl Iterator<Item = (&'a Branch, Option<TokenStream>)>,
    ) -> TokenStream {
        let (state, joined) = (state(), variable("joined"));
        let branches = branches.map(|(Branch { conditions, steps }, before)| {
            let steps = self.steps(steps);
            let before = before.map(|before| quote!(let #state = #before;));
            quote! {
                #(#conditions)*
                let #joined = ::efekt::__private::either(&#joined, &{ #before #steps #state });
            }
        });
        let branches: TokenStream = branches.collect();
        quote!({
            let #joined = ::efekt::__private::unreachable();
            #branches
            #joined
        })
    }

    /// Describes a condition and what follows if it is true or false, as an expression.
    fn decide(&mut self, condition: &Condition, then: &Steps, otherwise: &Steps) -> TokenStream {
        let (state, no) = (state(), variable("no"));
        if let Condition::Succeeds { slot, place } = condition
            && !self.is_checked
            && then.is_empty()
            && only_ends(otherwise)
        {
            return place.call("succeeded", &[&state, slot]);
        }
        let condition = self.condition(condition);
        let diverge = [then, otherwise].map(diverges);
        let then = self.steps(then);
        let otherwise = quote!(let #state = #no;)
            .into_iter()
            .chain(self.steps(otherwise));
        let otherwise: TokenStream = otherwise.collect();
        let branches = match diverge {
            [true, _] => quote!({ #then } #otherwise #state),
            [_, true] => quote!({ #otherwise } #then #state),
            _ => quote!(::efekt::__private::either(&{ #then #state }, &{ #otherwise #state })),
        };
        quote!({ let (#state, #no) = #condition; #branches })
    }

    /// Describes both orders of two parts, as an expression.
    fn any_order(&mut self, left: &Steps, right: &Steps) -> TokenStream {
        let state = state();
        let orders = [(left, right), (right, left)].map(|(first, second)| {
            let (first, second) = (self.steps(first), self.steps(second));
            quote!(&{ #first #second #state })
        });
        quote!(::efekt::__private::either(#(#orders),*))
    }

    /// Describes a block with a label, as an expression.
    fn block(&mut self, scope: usize, steps: &Steps) -> TokenStream {
        self.exits.push(Exits {
            scope,
            breaks: Some(Vec::new()),
            continues: None,
        });
        let state = state();
        let steps = self.steps(steps);
        let breaks = self.exits.pop().and_then(|exits| exits.breaks);
        let (slots, arrivals) = arrive(breaks);
        quote!({
            #slots
            let #state = { #steps #state };
            #arrivals
            #state
        })
    }

    /// Creates a slot for each scope that the jump can lead to, unless the scope does not matter.
    fn leave(&mut self, jump: &Jump) -> Vec<Ident> {
        let mut slots = Vec::new();
        for exits in &mut self.exits {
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
                slots.push(slot.clone());
                exits.push(Exit {
                    slot,
                    conditions: jump.conditions.clone(),
                });
            }
        }
        slots
    }

    /// Describes the states in which a condition is true and false, as a tuple.
    fn condition(&mut self, condition: &Condition) -> TokenStream {
        let (state, yes, no, other) = (state(), variable("yes"), variable("no"), variable("other"));
        match condition {
            Condition::Evaluate(steps) => {
                let steps = self.steps(steps);
                quote!({ #steps (#state, #state) })
            }
            Condition::Known(true) => quote!((#state, ::efekt::__private::unreachable())),
            Condition::Known(false) => quote!((::efekt::__private::unreachable(), #state)),
            Condition::Not(condition) => {
                let condition = self.condition(condition);
                quote!({ let (#yes, #no) = #condition; (#no, #yes) })
            }
            Condition::And(left, right) => {
                let left = self.condition(left);
                let right = self.condition(right);
                quote!({
                    let (#state, #no) = #left;
                    let (#yes, #other) = #right;
                    (#yes, ::efekt::__private::either(&#no, &#other))
                })
            }
            Condition::Or(left, right) => {
                let left = self.condition(left);
                let right = self.condition(right);
                quote!({
                    let (#yes, #state) = #left;
                    let (#other, #no) = #right;
                    (::efekt::__private::either(&#yes, &#other), #no)
                })
            }
            Condition::After(steps, condition) => {
                let steps = self.steps(steps);
                let condition = self.condition(condition);
                quote!({ #steps #condition })
            }
            Condition::Succeeds { slot, place } => {
                let outcomes = place.call("outcomes", &[&state, slot]);
                if !self.is_checked {
                    return outcomes;
                }
                let checks = [&yes, &no].map(|state| place.call("within_budget", &[state, slot]));
                quote!({
                    let (#yes, #no) = #outcomes;
                    #(#checks;)*
                    (#yes, #no)
                })
            }
            Condition::Outcome {
                success,
                failure,
                steps,
            } => {
                for scope in [success, failure] {
                    self.exits.push(Exits {
                        scope: *scope,
                        breaks: Some(Vec::new()),
                        continues: None,
                    });
                }
                let steps = self.steps(steps);
                let mut arrive = || arrive(self.exits.pop().and_then(|exits| exits.breaks));
                let (failure_slots, failures) = arrive();
                let (success_slots, successes) = arrive();
                let unreachable = quote!(let #state = ::efekt::__private::unreachable(););
                quote!({
                    #success_slots
                    #failure_slots
                    { #steps }
                    ({ #unreachable #successes #state }, { #unreachable #failures #state })
                })
            }
            Condition::Matches(condition, reach) => {
                let condition = self.condition(condition);
                let Reach { success, failure } = reach;
                let matched = part(*success != Extent::Nothing, *failure != Extent::Nothing);
                let others = part(
                    *success != Extent::Everything,
                    *failure != Extent::Everything,
                );
                quote!({
                    let (#yes, #no) = #condition;
                    (#matched, #others)
                })
            }
        }
    }

    /// Describes what a single iteration does if another one can follow.
    fn iteration(&mut self, iteration: &Loop) -> TokenStream {
        let Loop {
            scope,
            head,
            body,
            conditions,
        } = iteration;
        let (state, start) = (state(), start());
        self.exits.push(Exits {
            scope: *scope,
            breaks: None,
            continues: Some(Vec::new()),
        });
        let head = if let Head::While(condition) = head {
            let condition = self.condition(condition);
            quote!(let (#state, _) = #condition;)
        } else {
            TokenStream::new()
        };
        let body = self.steps(body);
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
                #arrivals
                #state
            };
        }
    }

    /// Describes a whole loop, as an expression.
    fn repeat(&mut self, iteration: &Loop) -> TokenStream {
        let Loop {
            scope, head, body, ..
        } = iteration;
        self.exits.push(Exits {
            scope: *scope,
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
        let (head, end) = match head {
            Head::For(_) => {
                let completed = quote! {
                    ::efekt::__private::completed(&#before, &#iteration, &#count)
                };
                (TokenStream::new(), completed)
            }
            Head::While(condition) => {
                let condition = self.condition(condition);
                (quote!(let (#state, #after) = #condition;), quote!(#after))
            }
            Head::Loop => (
                TokenStream::new(),
                quote!(::efekt::__private::unreachable()),
            ),
        };
        let is_jump = |kind: &Kind| matches!(kind, Kind::Jump(_));
        let body = (self.is_checked || any(body, is_jump)).then(|| self.steps(body));
        let breaks = self.exits.pop().and_then(|exits| exits.breaks);
        let (slots, arrivals) = arrive(breaks);
        quote!({
            #slots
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

/// The state after some of the outcomes of a condition, whose states are in variables.
fn part(has_successes: bool, has_failures: bool) -> TokenStream {
    let (yes, no) = (variable("yes"), variable("no"));
    match (has_successes, has_failures) {
        (true, true) => quote!(::efekt::__private::either(&#yes, &#no)),
        (true, false) => quote!(#yes),
        (false, true) => quote!(#no),
        (false, false) => quote!(::efekt::__private::unreachable()),
    }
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
