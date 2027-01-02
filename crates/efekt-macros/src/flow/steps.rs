//! What a function does, as far as its contract is concerned.

use std::collections::BTreeMap;

use proc_macro2::Ident;
use syn::Attribute;

use super::Place;
use super::adapters::Window;

/// What happens one after the other.
pub type Steps = Vec<Step>;

/// The positions at which the outcome of each stored result matters. Those of steps that follow are
/// greater.
pub type Uses = BTreeMap<usize, Vec<usize>>;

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
    /// The code that follows only runs if a slice has at least this number of elements. Otherwise, the
    /// function panics here.
    Require {
        slice: usize,
        length: u64,
    },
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
    /// An operation is awaited, whose outcome matters only later. The number identifies the result.
    Store {
        result: usize,
        slot: Ident,
        place: Place,
    },
    /// The outcome of a stored result is known, or it can be either one.
    Learn(usize, Option<bool>),
    /// One stored result has the outcome of another one.
    Copy {
        from: usize,
        to: usize,
        position: usize,
    },
    /// Nothing refers to these stored results any more.
    Forget(Vec<usize>),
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

impl Loop {
    /// Whether each iteration performs the same operations, one after the other, and nothing else.
    pub fn only_performs(&self) -> bool {
        let is_simple = match &self.head {
            Head::For { .. } => true,
            Head::While(condition) => condition.is_unknown(),
            Head::Loop => false,
        };
        let is_operation = |Step { conditions, kind }: &Step| {
            conditions.is_empty()
                && match kind {
                    Kind::Perform { .. } => true,
                    Kind::Loop(iteration) => iteration.only_performs(),
                    _ => false,
                }
        };
        is_simple && self.body.iter().all(is_operation)
    }
}

/// What decides whether another iteration follows.
#[derive(Clone)]
pub enum Head {
    /// A `for`. If the number of iterations is known, it is the type of a slot, or follows from a length. With both,
    /// the type of the slot says which of the elements the loop visits.
    For {
        slot: Option<Ident>,
        window: Option<Window>,
    },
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
    /// Whether a stored result is a success.
    Stored {
        result: usize,
        position: usize,
    },
    /// Whether a slice has at least this number of elements.
    Reaches {
        slice: usize,
        length: u64,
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

    /// What a value of this condition says about lengths after it has been evaluated.
    ///
    /// Whoever looks at the value again repeats nothing that has happened before. What else has decided about it is
    /// not known there.
    pub fn about_lengths(&self) -> Self {
        let both = |left: &Self, right: &Self| {
            let [left, right] = [left, right].map(|side| Box::new(side.about_lengths()));
            (!left.is_unknown() || !right.is_unknown()).then_some((left, right))
        };
        match self {
            Self::Known(_) | Self::Reaches { .. } => self.clone(),
            Self::After(_, condition) => condition.about_lengths(),
            Self::Not(condition) => match condition.about_lengths() {
                condition if condition.is_unknown() => condition,
                condition => Self::Not(Box::new(condition)),
            },
            Self::And(left, right) => {
                both(left, right).map_or_else(Self::unknown, |(left, right)| Self::And(left, right))
            }
            Self::Or(left, right) => {
                both(left, right).map_or_else(Self::unknown, |(left, right)| Self::Or(left, right))
            }
            Self::Evaluate(_)
            | Self::Succeeds { .. }
            | Self::Stored { .. }
            | Self::Outcome { .. }
            | Self::Matches(..) => Self::unknown(),
        }
    }

    /// Whether the outcome of an operation or of a stored result has an influence.
    pub fn is_about_outcome(&self) -> bool {
        match self {
            Self::Evaluate(_) | Self::Known(_) | Self::Reaches { .. } => false,
            Self::Not(condition) | Self::After(_, condition) => condition.is_about_outcome(),
            Self::And(left, right) | Self::Or(left, right) => {
                left.is_about_outcome() || right.is_about_outcome()
            }
            Self::Succeeds { .. }
            | Self::Stored { .. }
            | Self::Outcome { .. }
            | Self::Matches(..) => true,
        }
    }

    /// Calls a function for each length that has an influence.
    pub fn for_each_length(&self, found: &mut impl FnMut(usize, u64)) {
        match self {
            Self::Reaches { slice, length } => found(*slice, *length),
            Self::Not(condition) | Self::After(_, condition) | Self::Matches(condition, _) => {
                condition.for_each_length(found);
            }
            Self::And(left, right) | Self::Or(left, right) => {
                left.for_each_length(found);
                right.for_each_length(found);
            }
            Self::Evaluate(_)
            | Self::Known(_)
            | Self::Succeeds { .. }
            | Self::Stored { .. }
            | Self::Outcome { .. } => {}
        }
    }

    /// The stored result whose outcome decides, if nothing else does.
    pub fn stored(&self) -> Option<usize> {
        match self {
            Self::Stored { result, .. } => Some(*result),
            Self::Not(condition) | Self::Matches(condition, _) => condition.stored(),
            Self::After(steps, condition) if steps.is_empty() => condition.stored(),
            _ => None,
        }
    }

    /// The steps of the condition and its uses of stored results, if every step happens in any case.
    ///
    /// Then the condition is nothing but these steps where nobody needs its value.
    pub fn unconditional(&self) -> Option<(Steps, Vec<(usize, usize)>)> {
        match self {
            Self::Evaluate(steps) => Some((steps.clone(), Vec::new())),
            Self::Known(_) | Self::Reaches { .. } => Some(Default::default()),
            Self::Stored { result, position } => Some((Steps::new(), vec![(*result, *position)])),
            Self::Not(condition) | Self::Matches(condition, _) => condition.unconditional(),
            Self::After(first, condition) => {
                let (steps, uses) = condition.unconditional()?;
                Some((first.iter().cloned().chain(steps).collect(), uses))
            }
            Self::And(left, right) | Self::Or(left, right) => {
                let (steps, mut uses) = left.unconditional()?;
                let (others, more) = right.unconditional()?;
                uses.extend(more);
                others.is_empty().then_some((steps, uses))
            }
            Self::Succeeds { slot, place } => {
                let step = Step {
                    conditions: Vec::new(),
                    kind: Kind::Perform {
                        slot: slot.clone(),
                        place: *place,
                    },
                };
                Some((vec![step], Vec::new()))
            }
            Self::Outcome { .. } => None,
        }
    }

    fn parts(&self) -> Vec<&Steps> {
        match self {
            Self::Evaluate(steps) | Self::Outcome { steps, .. } => vec![steps],
            Self::Known(_) | Self::Succeeds { .. } | Self::Stored { .. } | Self::Reaches { .. } => {
                Vec::new()
            }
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
    pub fn parts(&self) -> Vec<&Steps> {
        match self {
            Self::Perform { .. }
            | Self::CanEnd(..)
            | Self::Diverge
            | Self::Require { .. }
            | Self::Jump(_)
            | Self::Store { .. }
            | Self::Learn(..)
            | Self::Copy { .. }
            | Self::Forget(_) => Vec::new(),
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
                Head::For { .. } | Head::Loop => vec![body],
            },
        }
    }

    pub fn any(&self, predicate: fn(&Self) -> bool) -> bool {
        predicate(self) || self.parts().into_iter().any(|steps| any(steps, predicate))
    }
}

pub fn any(steps: &Steps, predicate: fn(&Kind) -> bool) -> bool {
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
        Kind::CanEnd(..) | Kind::Diverge | Kind::Require { .. } | Kind::Jump(_) => true,
        Kind::Either(branches) => branches.is_empty(),
        Kind::Select(_, branches) => branches.is_empty(),
        Kind::Loop(Loop { head, .. }) => !matches!(head, Head::For { .. }),
        Kind::Perform { .. }
        | Kind::Aside(_)
        | Kind::AnyOrder(..)
        | Kind::If(..)
        | Kind::Block { .. }
        | Kind::Store { .. }
        | Kind::Learn(..)
        | Kind::Copy { .. }
        | Kind::Forget(_) => false,
    };
    any(left, is_exit) && !right.is_empty() || any(right, is_exit) && !left.is_empty()
}

#[cfg(test)]
mod tests {
    use proc_macro2::Span;

    use super::*;

    #[test]
    fn a_stored_condition_keeps_only_what_it_says_about_lengths() {
        let reaches = |length| Box::new(Condition::Reaches { slice: 0, length });
        let operation = || Condition::Succeeds {
            slot: Ident::new("slot", Span::call_site()),
            place: Place::at(Span::call_site()),
        };
        let steps = || {
            let kind = Kind::Diverge;
            let conditions = Vec::new();
            vec![Step { conditions, kind }]
        };
        let conditions = [
            Condition::And(reaches(1), Box::new(operation())),
            Condition::Or(Box::new(Condition::Evaluate(steps())), reaches(2)),
            Condition::Not(Box::new(Condition::After(steps(), reaches(3)))),
        ];
        for condition in conditions {
            let about = condition.about_lengths();
            assert!(about.parts().into_iter().all(Vec::is_empty));
            assert!(!about.is_unknown() && !about.is_about_outcome());
            let mut lengths = [Vec::new(), Vec::new()];
            condition.for_each_length(&mut |slice, length| lengths[0].push((slice, length)));
            about.for_each_length(&mut |slice, length| lengths[1].push((slice, length)));
            assert_eq!(lengths[0], lengths[1]);
        }
        let others = [
            operation(),
            Condition::Evaluate(steps()),
            Condition::Not(Box::new(operation())),
            Condition::And(Box::new(operation()), Box::new(Condition::unknown())),
        ];
        assert!(
            others
                .iter()
                .all(|other| other.about_lengths().is_unknown())
        );
    }
}
