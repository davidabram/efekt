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
    CanEnd(Place),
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
    /// A block that a `break` can leave.
    Block {
        scope: usize,
        steps: Steps,
    },
    Loop(Loop),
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
            Self::Evaluate(steps) => vec![steps],
            Self::Known(_) => Vec::new(),
            Self::Not(condition) => condition.parts(),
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
            Self::Perform { .. } | Self::CanEnd(_) | Self::Diverge | Self::Jump(_) => Vec::new(),
            Self::Aside(steps) | Self::Block { steps, .. } => vec![steps],
            Self::Either(branches) => branches.iter().map(|branch| &branch.steps).collect(),
            Self::AnyOrder(left, right) => vec![left, right],
            Self::If(condition, then, otherwise) => {
                let parts = condition.parts().into_iter();
                parts.chain([then, otherwise]).collect()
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
        Kind::CanEnd(_) | Kind::Diverge | Kind::Jump(_) => true,
        Kind::Either(branches) => branches.is_empty(),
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
        match kind {
            Kind::Perform { slot, place } => {
                let next = place.call("after", &[&state, slot]);
                let next = quote!(#(#conditions)* let #state = #next;);
                let check = self.is_checked.then(|| {
                    let check = place.call("within_budget", &[&state, slot]);
                    quote!(#(#conditions)* #check;)
                });
                quote!(#next #check)
            }
            Kind::CanEnd(place) => {
                let check = self.is_checked.then(|| {
                    let check = place.call("can_end", &[&state]);
                    quote!(#(#conditions)* #check;)
                });
                quote!(#check)
            }
            Kind::Diverge => {
                quote!(#(#conditions)* let #state = ::efekt::__private::unreachable();)
            }
            Kind::Jump(jump) => {
                let leave =
                    |slot| quote!(#(#conditions)* ::efekt::__private::leave(&#state, &#slot););
                self.leave(jump).into_iter().map(leave).collect()
            }
            Kind::Aside(steps) => {
                let steps = self.steps(steps);
                quote!(#(#conditions)* { #steps })
            }
            Kind::Either(branches) => {
                let joined = variable("joined");
                let branches = branches.iter().map(|branch| {
                    let Branch { conditions, steps } = branch;
                    let steps = self.steps(steps);
                    quote! {
                        #(#conditions)*
                        let #joined = ::efekt::__private::either(&#joined, &{ #steps #state });
                    }
                });
                let branches: TokenStream = branches.collect();
                quote! {
                    #(#conditions)*
                    let #state = {
                        let #joined = ::efekt::__private::unreachable();
                        #branches
                        #joined
                    };
                }
            }
            Kind::AnyOrder(left, right) => {
                let description = self.any_order(left, right);
                quote!(#(#conditions)* let #state = #description;)
            }
            Kind::If(condition, then, otherwise) => {
                let no = variable("no");
                let condition = self.condition(condition);
                let then = self.steps(then);
                let otherwise = self.steps(otherwise);
                quote! {
                    #(#conditions)*
                    let #state = {
                        let (#state, #no) = #condition;
                        ::efekt::__private::either(
                            &{ #then #state },
                            &{ let #state = #no; #otherwise #state },
                        )
                    };
                }
            }
            Kind::Block { scope, steps } => {
                let description = self.block(*scope, steps);
                quote!(#(#conditions)* let #state = #description;)
            }
            Kind::Loop(iteration) if !self.is_checked || self.is_in_loop => {
                let description = self.repeat(iteration);
                quote!(#(#conditions)* let #state = #description;)
            }
            Kind::Loop(iteration) => {
                let start = start();
                let mut iterations = TokenStream::new();
                describe_iterations(kind, &mut iterations);
                self.is_in_loop = true;
                let description = self.repeat(iteration);
                self.is_in_loop = false;
                quote! {
                    #(#conditions)*
                    let #state = {
                        let #start = ::efekt::__private::fresh(&#state);
                        #iterations
                        #description
                    };
                }
            }
        }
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
