//! Finds out which slices a function uses, and what it finds out about their lengths.
//!
//! What a name refers to is not for a macro to say. Wherever the description relies on a slice, the variable for
//! its length is compared with that of the parameter, see `efekt::__private::known`.

use std::collections::BTreeMap;

use proc_macro2::{Ident, Literal, Span};
use quote::{ToTokens, quote};
use syn::{BinOp, Expr, ExprIndex, ExprLit, ExprReference, Lit, RangeLimits};

use super::iterations::within_parentheses;
use super::steps::{Condition, Kind};
use super::{Place, Tracer, attributes, generated_call, named};
use crate::{names, number};

/// The length of a slice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Size {
    /// A parameter, by its position among the slices, without some of its elements.
    Slice { slice: usize, skipped: u64 },
    /// A literal.
    Constant(u64),
}

/// A slice whose length is known.
#[derive(Clone)]
pub struct Measured {
    pub size: Size,
    /// The variable next to that of the slice, unless the expression is only a part of a slice. Then the
    /// bounds of the part have been compared already.
    pub companion: Option<Ident>,
}

/// Greater numbers are not followed, so that no sum of them is too large.
const LIMIT: u64 = 1_000_000_000_000_000_000;

impl Size {
    /// The variable for the length of a parameter. The user can neither see nor hide it.
    pub fn of(slice: usize) -> Ident {
        names::variable(&format!("slice{slice}"), Span::call_site())
    }

    /// An expression with the length as its type.
    pub fn claim(self, span: Span) -> Expr {
        let argument = |number| Some(Literal::u64_unsuffixed(number).into_token_stream());
        match self {
            Self::Slice { slice, skipped: 0 } => named(Self::of(slice)),
            Self::Slice { slice, skipped } => {
                let skipped = argument(skipped).map(|skipped| quote!(#skipped, _));
                generated_call("part", skipped, [named(Self::of(slice))], span)
            }
            Self::Constant(length) => generated_call("constant", argument(length), [], span),
        }
    }

    /// Whether the slice has at least this number of elements.
    pub fn reaches(self, least: u64) -> Condition {
        match self {
            Self::Slice { slice, skipped } => Condition::Reaches {
                slice,
                length: skipped.saturating_add(least),
            },
            Self::Constant(length) => Condition::Known(length >= least),
        }
    }

    /// The length without some elements. The slice has to have them.
    pub fn without(self, count: u64) -> Option<Self> {
        match self {
            Self::Slice { slice, skipped } => {
                let skipped = skipped.checked_add(count)?;
                (skipped < LIMIT).then_some(Self::Slice { slice, skipped })
            }
            Self::Constant(length) => Some(Self::Constant(length.checked_sub(count)?)),
        }
    }
}

/// A literal without a suffix, or with the one of a length.
fn literal(expression: &Expr) -> Option<u64> {
    let Expr::Lit(ExprLit {
        attrs,
        lit: Lit::Int(literal),
    }) = within_parentheses(expression)
    else {
        return None;
    };
    let is_plain = attrs.is_empty() && ["", "usize"].contains(&literal.suffix());
    let value = literal.base10_parse().ok().filter(|_| is_plain);
    value.filter(|value| *value < LIMIT)
}

/// What a comparison says about the length of a slice.
pub struct Comparison<'a> {
    /// The slice, which has to be a variable.
    pub slice: &'a Expr,
    operator: Operator,
    number: u64,
}

#[derive(Clone, Copy)]
enum Operator {
    /// The length is at least the number.
    AtLeast,
    Equal,
}

impl<'a> Comparison<'a> {
    /// Finds `items.is_empty()`, or a comparison of `items.len()` with a literal. The flag tells whether the
    /// result is the opposite.
    pub fn of(expression: &'a Expr) -> Option<(Self, bool)> {
        let length = |expression: &'a Expr| match within_parentheses(expression) {
            Expr::MethodCall(call) => number::length_of(call),
            _ => None,
        };
        match expression {
            Expr::MethodCall(call) => {
                let slice = number::receiver_of(call, "is_empty")?;
                let comparison = Self {
                    slice,
                    operator: Operator::AtLeast,
                    number: 1,
                };
                Some((comparison, true))
            }
            Expr::Binary(operation) if operation.attrs.is_empty() => {
                let (left, right) = (&*operation.left, &*operation.right);
                let (slice, number, is_reversed) = match (length(left), length(right)) {
                    (Some(slice), None) => (slice, literal(right)?, false),
                    (None, Some(slice)) => (slice, literal(left)?, true),
                    _ => return None,
                };
                let (operator, number, is_opposite) = match (operation.op, is_reversed) {
                    (BinOp::Eq(_), _) => (Operator::Equal, number, false),
                    (BinOp::Ne(_), _) => (Operator::Equal, number, true),
                    (BinOp::Ge(_), false) | (BinOp::Le(_), true) => {
                        (Operator::AtLeast, number, false)
                    }
                    (BinOp::Lt(_), false) | (BinOp::Gt(_), true) => {
                        (Operator::AtLeast, number, true)
                    }
                    (BinOp::Gt(_), false) | (BinOp::Lt(_), true) => {
                        (Operator::AtLeast, number + 1, false)
                    }
                    (BinOp::Le(_), false) | (BinOp::Ge(_), true) => {
                        (Operator::AtLeast, number + 1, true)
                    }
                    _ => return None,
                };
                let comparison = Self {
                    slice,
                    operator,
                    number,
                };
                Some((comparison, is_opposite))
            }
            _ => None,
        }
    }

    /// The result of the comparison for a slice of this size.
    pub fn of_size(&self, size: Size) -> Condition {
        let least = size.reaches(self.number);
        match self.operator {
            Operator::AtLeast => least,
            Operator::Equal => {
                let more = size.reaches(self.number + 1);
                Condition::And(Box::new(least), Box::new(Condition::Not(Box::new(more))))
            }
        }
    }
}

/// The positions in `items[1..3]` or `items[0]`, if they are literals.
#[derive(Clone, Copy)]
pub struct Bounds {
    /// The function panics if the slice has fewer elements.
    pub required: u64,
    /// The length of the part, unless this is a single element.
    pub part: Option<Part>,
}

#[derive(Clone, Copy)]
pub enum Part {
    /// All elements except for the first ones.
    Without(u64),
    Constant(u64),
}

impl Bounds {
    pub fn of(index: &Expr) -> Option<Self> {
        let Expr::Range(range) = within_parentheses(index) else {
            return Some(Self {
                required: literal(index)? + 1,
                part: None,
            });
        };
        if !range.attrs.is_empty() {
            return None;
        }
        let limit = |limit: &Option<Box<Expr>>| limit.as_deref().map(literal);
        let start = match limit(&range.start) {
            Some(start) => start?,
            None => 0,
        };
        let Some(end) = limit(&range.end) else {
            return Some(Self {
                required: start,
                part: Some(Part::Without(start)),
            });
        };
        let end = end? + u64::from(matches!(range.limits, RangeLimits::Closed(_)));
        Some(Self {
            required: end,
            part: Some(Part::Constant(end.checked_sub(start)?)),
        })
    }

    /// The size of the part, if the slice has enough elements.
    pub fn of_size(self, size: Size) -> Option<Size> {
        match self.part? {
            Part::Without(count) => size.without(count),
            Part::Constant(length) => Some(Size::Constant(length)),
        }
    }
}

/// Finds the slice that an expression such as `items` or `&items[1..]` refers to. `variable` looks up a name.
pub fn measured(
    expression: &Expr,
    variable: &dyn Fn(&Expr) -> Option<Measured>,
) -> Option<Measured> {
    if !attributes(expression).is_empty() {
        return None;
    }
    match within_parentheses(expression) {
        path @ Expr::Path(_) => variable(path),
        Expr::Reference(ExprReference {
            attrs,
            mutability: None,
            expr,
            ..
        }) if attrs.is_empty() => match within_parentheses(expr) {
            Expr::Index(index) => part(index, variable),
            _ => None,
        },
        _ => None,
    }
}

/// Finds the slice that `items[1..]` is a part of.
pub fn part(index: &ExprIndex, variable: &dyn Fn(&Expr) -> Option<Measured>) -> Option<Measured> {
    let size = Bounds::of(&index.index)?.of_size(whole(index, variable)?.size)?;
    Some(Measured {
        size,
        companion: None,
    })
}

/// Finds the slice of which an expression takes a part.
pub fn whole(index: &ExprIndex, variable: &dyn Fn(&Expr) -> Option<Measured>) -> Option<Measured> {
    place(&index.expr, variable).filter(|_| index.attrs.is_empty())
}

/// Finds the slice in an expression such as `items` or `items[1..]`, of which something takes a reference.
pub fn place(expression: &Expr, variable: &dyn Fn(&Expr) -> Option<Measured>) -> Option<Measured> {
    match within_parentheses(expression) {
        Expr::Index(index) => part(index, variable),
        slice => measured(slice, variable),
    }
}

/// What the description of a function knows about the lengths of slices.
#[derive(Default)]
pub struct Slices {
    /// Which of the slices the contract depends on. What is known about the others has no influence.
    pub mentioned: Vec<bool>,
    /// Whether the function is described for each case of the lengths.
    pub is_divided: bool,
    /// Whether the description relies on a length in a way that only the description of cases supports.
    pub needs_cases: bool,
    /// The lengths of the arguments of calls, by the names of their slots.
    pub calls: BTreeMap<String, Vec<Option<Size>>>,
}

impl Tracer {
    /// The slice that an expression refers to, if its length is known.
    pub fn measured(&self, expression: &Expr) -> Option<Measured> {
        let measured = measured(expression, &|name| self.bindings.measured(name));
        measured.filter(|measured| self.is_exact(measured))
    }

    /// Whether the description can say how long a slice is.
    ///
    /// No case depends on a slice that the contract does not mention. So nobody would know whether the slice is
    /// long enough to have a part.
    pub fn is_exact(&self, measured: &Measured) -> bool {
        matches!(measured.size, Size::Slice { skipped: 0, .. }) || self.is_mentioned(measured)
    }

    fn is_mentioned(&self, measured: &Measured) -> bool {
        match measured.size {
            Size::Slice { slice, .. } => self.slices.mentioned.get(slice) == Some(&true),
            Size::Constant(_) => true,
        }
    }

    /// An expression whose type is the length of a slice.
    ///
    /// It only compiles if the name of the slice means what the description takes it for.
    pub fn length(&mut self, measured: &Measured, span: Span) -> Expr {
        let is_whole = matches!(measured.size, Size::Slice { skipped: 0, .. });
        self.slices.needs_cases |= measured.companion.is_none() || !is_whole;
        match &measured.companion {
            Some(companion) if !self.slices.is_divided => named(companion.clone()),
            _ => self.known(measured.size.claim(span), measured, span),
        }
    }

    /// An expression with the same value, which only compiles if the name of a slice means what the description
    /// takes it for.
    pub fn known(&self, value: Expr, measured: &Measured, span: Span) -> Expr {
        let Some(companion) = measured
            .companion
            .clone()
            .filter(|_| self.slices.is_divided)
        else {
            return value;
        };
        let arguments = [value, named(companion), measured.size.claim(span)];
        generated_call("known", None, arguments, span)
    }

    /// Describes what a comparison says about the length of a slice.
    ///
    /// Returns nothing without describing anything if that does not matter for the contract.
    pub fn comparison(&mut self, expression: &mut Expr) -> Option<Condition> {
        let (comparison, is_opposite) = Comparison::of(expression)?;
        let measured = self.bindings.measured(comparison.slice)?;
        if !self.is_mentioned(&measured) {
            return None;
        }
        let condition = comparison.of_size(measured.size);
        self.slices.needs_cases |= matches!(measured.size, Size::Constant(_));
        self.expression(expression);
        self.verify(expression, &measured);
        Some(if is_opposite {
            Condition::Not(Box::new(condition))
        } else {
            condition
        })
    }

    /// Lets an expression compile only if the name of a slice means what the description takes it for.
    fn verify(&self, expression: &mut Expr, measured: &Measured) {
        let span = Place::of(expression).first.resolved_at(Span::call_site());
        let value = std::mem::replace(expression, Expr::PLACEHOLDER);
        *expression = self.known(value, measured, span);
    }

    /// Describes `items[index]`. If the function continues, the slice has enough elements.
    pub fn index(&mut self, index: &mut ExprIndex) {
        let bounds = Bounds::of(&index.index);
        let whole = whole(index, &|name| self.bindings.measured(name));
        let whole = whole.filter(|measured| self.is_mentioned(measured));
        self.expression(&mut index.expr);
        self.expression(&mut index.index);
        let Some((bounds, measured)) = bounds.zip(whole) else {
            return;
        };
        self.verify(&mut index.index, &measured);
        match measured.size.reaches(bounds.required) {
            Condition::Reaches { slice, length } if length > 0 => {
                self.push(Kind::Require { slice, length });
            }
            Condition::Known(false) => self.push(Kind::Diverge),
            _ => {}
        }
    }
}
