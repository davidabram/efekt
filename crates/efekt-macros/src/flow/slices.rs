//! Finds out which slices a function uses, and what it finds out about their lengths.
//!
//! What a name refers to is not for a macro to say. Wherever the description relies on a slice, the variable for
//! its length is compared with that of the parameter, see `efekt::__private::known`.

use std::collections::BTreeMap;

use proc_macro2::{Ident, Literal, Span, TokenStream};
use quote::{ToTokens, quote};
use syn::{
    BinOp, Expr, ExprBinary, ExprGroup, ExprIndex, ExprLit, ExprParen, ExprReference, ExprUnary,
    Lit, Pat, RangeLimits, Stmt, UnOp,
};

use super::bindings::{self, Companion, Fact};
use super::iterations::within_parentheses;
use super::outcomes::has_guard;
use super::patterns::Subject;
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

/// What holds the elements of a slice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    /// `&[T]`, whose own methods come before all others.
    Slice,
    /// `Vec<T>` or a reference to it.
    Vector { is_owned: bool },
    /// `[T; N]` or a reference to it.
    Array { is_owned: bool },
}

impl Form {
    /// The form of a reference, unless this is a reference already.
    fn borrowed(self) -> Option<Self> {
        match self {
            Self::Vector { is_owned: true } => Some(Self::Vector { is_owned: false }),
            Self::Array { is_owned: true } => Some(Self::Array { is_owned: false }),
            _ => None,
        }
    }

    /// Whether a value of this form is a reference, which can be copied.
    const fn is_reference(self) -> bool {
        !matches!(
            self,
            Self::Vector { is_owned: true } | Self::Array { is_owned: true }
        )
    }

    /// Requires that a method is the one of a slice, for each type on which the compiler looks for another one
    /// before it gets there. Nothing is necessary for a method that it finds first.
    fn evidence(self, value: &Expr, method: &Ident) -> TokenStream {
        let name = method.to_string();
        let (is_owned, is_own, is_array) = match self {
            Self::Slice => return TokenStream::new(),
            Self::Vector { is_owned } => {
                let own = ["as_slice", "is_empty", "len"];
                (is_owned, own.contains(&&*name), false)
            }
            Self::Array { is_owned } => (is_owned, name == "as_slice", true),
        };
        if !METHODS.contains(&&*name) {
            return TokenStream::new();
        }
        let candidates = [
            (is_owned || !is_own, quote!(&#value)),
            (!is_own, quote!(&&#value)),
            (!is_own && is_array && !is_owned, quote!(&*#value)),
        ];
        let candidates = candidates
            .into_iter()
            .filter(|(is_possible, _)| *is_possible);
        let checks = candidates.map(|(_, candidate)| {
            quote! {
                ::efekt::__private::is_inherent(&{
                    use ::efekt::__private::SliceMethods as _;
                    ::efekt::__private::like(#candidate).#method()
                });
            }
        });
        checks.collect()
    }
}

/// The methods of a slice that say something about its length.
const METHODS: [&str; 10] = [
    "as_slice",
    "first",
    "get",
    "is_empty",
    "iter",
    "last",
    "len",
    "split_at",
    "split_first",
    "split_last",
];

/// A slice whose length is known.
#[derive(Clone)]
pub struct Measured {
    pub size: Size,
    pub form: Form,
    /// The variable next to that of the slice, unless the expression is only a part of a slice. Then the
    /// bounds of the part have been compared already.
    pub companion: Option<Companion>,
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

    /// The length without some elements, or 0 if there are fewer. Only a [`Window`](super::adapters::Window) can
    /// have such a size, because nobody knows whether the slice has these elements.
    pub fn after(self, count: u64) -> Option<Self> {
        match self {
            Self::Slice { .. } => self.without(count),
            Self::Constant(length) => Some(Self::Constant(length.saturating_sub(count))),
        }
    }
}

/// A literal without a suffix, or with the one of a length.
pub fn literal(expression: &Expr) -> Option<u64> {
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
    pub operand: Operand<'a>,
    operator: Operator,
    number: u64,
}

/// An expression that is a length if it refers to the right variable.
#[derive(Clone, Copy)]
pub enum Operand<'a> {
    /// The variable is a slice, and the expression is a call of its method `len` or `is_empty`.
    Slice(&'a Expr),
    /// The variable is the length.
    Length(&'a Expr),
}

impl<'a> Operand<'a> {
    pub fn of(expression: &'a Expr) -> Option<Self> {
        match within_parentheses(expression) {
            Expr::MethodCall(call) => number::length_of(call).map(Self::Slice),
            path @ Expr::Path(_) => Some(Self::Length(path)),
            _ => None,
        }
    }
}

#[derive(Clone, Copy)]
enum Operator {
    /// The length is at least the number.
    AtLeast,
    Equal,
}

impl<'a> Comparison<'a> {
    /// Finds `items.is_empty()`, or a comparison of `items.len()` or a variable with a literal. The flag tells
    /// whether the result is the opposite.
    pub fn of(expression: &'a Expr) -> Option<(Self, bool)> {
        match expression {
            Expr::MethodCall(call) => {
                let slice = number::receiver_of(call, "is_empty")?;
                let comparison = Self {
                    operand: Operand::Slice(slice),
                    operator: Operator::AtLeast,
                    number: 1,
                };
                Some((comparison, true))
            }
            Expr::Binary(operation) if operation.attrs.is_empty() => {
                let (left, right) = (&*operation.left, &*operation.right);
                let (operand, number, is_reversed) = match (Operand::of(left), Operand::of(right)) {
                    (Some(operand), None) => (operand, literal(right)?, false),
                    (None, Some(operand)) => (operand, literal(left)?, true),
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
                    operand,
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
}

impl Part {
    /// The size of the part, if the slice has enough elements.
    fn of_size(self, size: Size) -> Option<Size> {
        match self {
            Self::Without(count) => size.without(count),
            Self::Constant(length) => Some(Size::Constant(length)),
        }
    }
}

/// What a method returns only if the slice has enough elements.
struct Access<'a> {
    slice: &'a Expr,
    required: u64,
    /// The parts that a pattern can name, in this order.
    parts: Option<[Part; 2]>,
    /// Whether the method returns an `Option`, instead of a panic.
    is_optional: bool,
}

impl<'a> Access<'a> {
    fn of(expression: &'a Expr) -> Option<Self> {
        let Expr::MethodCall(call) = within_parentheses(expression) else {
            return None;
        };
        if !call.attrs.is_empty() || call.turbofish.is_some() {
            return None;
        }
        let mut arguments = call.args.iter();
        let argument = arguments.next();
        if arguments.next().is_some() {
            return None;
        }
        let name = call.method.to_string();
        let (required, parts, is_optional) = match (&*name, argument) {
            ("first" | "last", None) => (1, None, true),
            ("split_first" | "split_last", None) => {
                (1, Some([Part::Constant(1), Part::Without(1)]), true)
            }
            ("get", Some(index)) => (literal(index)? + 1, None, true),
            ("split_at", Some(middle)) => {
                let middle = literal(middle)?;
                let parts = [Part::Constant(middle), Part::Without(middle)];
                (middle, Some(parts), false)
            }
            _ => return None,
        };
        Some(Self {
            slice: &call.receiver,
            required,
            parts,
            is_optional,
        })
    }
}

/// Something about lengths that a pattern gives a name.
pub struct Named {
    name: Ident,
    fact: Fact,
    /// The position of the name, see [`Bindings::position_of`](super::bindings::Bindings::position_of).
    position: usize,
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
            path @ Expr::Path(_) => {
                let list = variable(path)?;
                let form = list.form.borrowed()?;
                Some(Measured { form, ..list })
            }
            _ => None,
        },
        Expr::MethodCall(call) => {
            let list = variable(number::receiver_of(call, "as_slice")?)?;
            (list.form != Form::Slice).then_some(Measured {
                form: Form::Slice,
                ..list
            })
        }
        _ => None,
    }
}

/// Finds the slice that `items[1..]` is a part of.
pub fn part(index: &ExprIndex, variable: &dyn Fn(&Expr) -> Option<Measured>) -> Option<Measured> {
    let part = Bounds::of(&index.index)?.part?;
    let size = part.of_size(whole(index, variable)?.size)?;
    Some(Measured {
        size,
        form: Form::Slice,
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

    pub fn is_mentioned(&self, measured: &Measured) -> bool {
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
            Some(companion) if !self.slices.is_divided => named(self.confirm(companion)),
            _ => self.known(measured.size.claim(span), measured, span),
        }
    }

    /// The name of a companion, after the compiler has confirmed that no macro has replaced the variable.
    fn confirm(&mut self, companion: &Companion) -> Ident {
        self.confirmations.extend(companion.confirmation.clone());
        companion.name.clone()
    }

    /// An expression with the same value, which only compiles if the name of a slice means what the description
    /// takes it for.
    pub fn known(&mut self, value: Expr, measured: &Measured, span: Span) -> Expr {
        let companion = measured.companion.as_ref();
        let Some(companion) = companion.filter(|_| self.slices.is_divided) else {
            return value;
        };
        let companion = named(self.confirm(companion));
        let arguments = [value, companion, measured.size.claim(span)];
        generated_call("known", None, arguments, span)
    }

    /// Describes what a comparison says about the length of a slice.
    ///
    /// Returns nothing without describing anything if that does not matter for the contract.
    pub fn comparison(&mut self, expression: &mut Expr) -> Option<Condition> {
        let (comparison, is_opposite) = Comparison::of(expression)?;
        let measured = self.operand(comparison.operand)?;
        if !self.is_mentioned(&measured) {
            return None;
        }
        let condition = comparison.of_size(measured.size);
        self.prove_literal(comparison.number);
        self.slices.needs_cases |= matches!(measured.size, Size::Constant(_));
        self.expression(expression);
        self.verify(expression, &measured);
        Some(if is_opposite {
            Condition::Not(Box::new(condition))
        } else {
            condition
        })
    }

    /// The length of the variable in an expression.
    pub fn operand(&self, operand: Operand) -> Option<Measured> {
        match operand {
            Operand::Slice(slice) => self.bindings.measured(slice),
            Operand::Length(length) => self.bindings.length(length),
        }
    }

    /// Describes a variable that holds the value of a condition about lengths. The condition has been evaluated
    /// before, so nothing happens here.
    ///
    /// Returns nothing without describing anything if this is no such variable.
    pub fn predicate(&mut self, expression: &mut Expr) -> Option<Condition> {
        let (condition, number, companion) = self.bindings.condition(expression)?;
        self.expression(expression);
        if self.slices.is_divided {
            let span = Place::of(expression).first.resolved_at(Span::call_site());
            let value = std::mem::replace(expression, Expr::PLACEHOLDER);
            let companion = named(self.confirm(&companion));
            let arguments = [value, companion, Self::number(number, span)];
            *expression = generated_call("known", None, arguments, span);
        }
        Some(condition)
    }

    /// An expression whose type identifies a condition.
    fn number(number: usize, span: Span) -> Expr {
        let number = Literal::usize_unsuffixed(number).into_token_stream();
        generated_call("fact", Some(number), [], span)
    }

    /// Whether a condition says something about a length that the contract depends on.
    pub fn is_about_lengths(&self, condition: &Expr) -> bool {
        if !attributes(condition).is_empty() {
            return false;
        }
        match condition {
            Expr::Binary(ExprBinary {
                left,
                op: BinOp::And(_) | BinOp::Or(_),
                right,
                ..
            }) => self.is_about_lengths(left) || self.is_about_lengths(right),
            Expr::Group(ExprGroup { expr, .. })
            | Expr::Paren(ExprParen { expr, .. })
            | Expr::Unary(ExprUnary {
                op: UnOp::Not(_),
                expr,
                ..
            }) => self.is_about_lengths(expr),
            _ => {
                let comparison = || {
                    let (comparison, _) = Comparison::of(condition)?;
                    self.operand(comparison.operand)
                };
                comparison().is_some_and(|measured| self.is_mentioned(&measured))
                    || self.bindings.condition(condition).is_some()
            }
        }
    }

    /// The value about whose length a pattern can say something.
    pub fn subject(&self, value: &Expr) -> Option<Subject> {
        let length = || Operand::of(value).and_then(|operand| self.operand(operand));
        let list = measured(value, &|name| self.bindings.measured(name));
        let subject = list
            .filter(|list| list.form.is_reference())
            .map(Subject::List)
            .or_else(|| length().map(Subject::Length))?;
        self.is_mentioned(subject.measured()).then_some(subject)
    }

    /// Describes such a value, which decides what follows.
    pub fn examine(&mut self, value: &mut Expr, subject: &Subject) {
        let measured = subject.measured();
        self.slices.needs_cases |= matches!(measured.size, Size::Constant(_));
        self.expression(value);
        self.verify(value, measured);
    }

    /// Describes whether a pattern matches, if that depends on a length.
    ///
    /// Returns nothing without describing anything if it does not.
    pub fn match_length(&mut self, pattern: &Pat, value: &mut Expr) -> Option<Condition> {
        let subject = self.subject(value)?;
        let matched = subject.matched(pattern);
        if has_guard(pattern) || matched.is_unknown() || matched.is_complete() {
            return None;
        }
        self.prove_names(&matched.variables);
        self.prove_literal(matched.literal);
        let steps = self.part(|tracer| tracer.examine(value, &subject));
        let condition = matched.condition(subject.measured().size);
        Some(if steps.is_empty() {
            condition
        } else {
            Condition::After(steps, Box::new(condition))
        })
    }

    /// Lets an expression compile only if the name of a slice means what the description takes it for.
    fn verify(&mut self, expression: &mut Expr, measured: &Measured) {
        let span = Place::of(expression).first.resolved_at(Span::call_site());
        let value = std::mem::replace(expression, Expr::PLACEHOLDER);
        *expression = self.known(value, measured, span);
    }

    /// The slice of which an expression needs some elements, if the contract depends on its length.
    fn accessed<'a>(&self, expression: &'a Expr) -> Option<(Access<'a>, Measured)> {
        let access = Access::of(expression)?;
        let slice = place(access.slice, &|name| self.bindings.measured(name))?;
        self.is_mentioned(&slice).then_some((access, slice))
    }

    /// The slice from which a method returns something in an `Option`, and how many elements it needs for that.
    pub fn optional(&self, expression: &Expr) -> Option<(Measured, u64)> {
        let (access, slice) = self.accessed(expression)?;
        access.is_optional.then_some((slice, access.required))
    }

    /// Describes such a method call. The condition tells whether it returns something.
    pub fn presence(&mut self, call: &mut Expr, slice: &Measured, required: u64) -> Condition {
        self.prove_literal(required);
        self.slices.needs_cases |= matches!(slice.size, Size::Constant(_));
        let steps = self.part(|tracer| tracer.expression(call));
        self.verify(call, slice);
        let condition = slice.size.reaches(required);
        if steps.is_empty() {
            condition
        } else {
            Condition::After(steps, Box::new(condition))
        }
    }

    /// Describes a method call, and proves that the method is the one of a slice.
    pub fn method(&mut self, expression: &mut Expr) {
        let access = self.accessed(expression);
        let access = access.filter(|(access, _)| !access.is_optional);
        let access = access.map(|(Access { required, .. }, slice)| (slice, required));
        let Expr::MethodCall(call) = expression else {
            return;
        };
        let list = measured(&call.receiver, &|name| self.bindings.measured(name));
        if let Some(list) = list.filter(|list| self.is_mentioned(list)) {
            self.require(&list.form.evidence(&call.receiver, &call.method));
        }
        self.expression(&mut call.receiver);
        self.expressions(&mut call.args);
        if let Some((slice, required)) = access {
            self.prove_literal(required);
            self.verify(expression, &slice);
            self.need(slice.size, required);
        }
    }

    /// What a pattern names if it matches this value.
    pub fn parts(&self, pattern: &Pat, value: &Expr) -> Vec<(Ident, Fact)> {
        if let Some(subject) = self.subject(value) {
            return subject.named(pattern);
        }
        let parts = || {
            let (access, slice) = self.accessed(value)?;
            let pattern = without_guard(pattern);
            let pattern = if access.is_optional {
                let Pat::TupleStruct(variant) = pattern else {
                    return None;
                };
                let (pattern, None) = (variant.elems.first()?, variant.elems.get(1)) else {
                    return None;
                };
                without_guard(pattern)
            } else {
                pattern
            };
            let Pat::Tuple(tuple) = pattern else {
                return None;
            };
            let parts = access
                .parts
                .filter(|parts| tuple.elems.len() == parts.len())?;
            let skipped = usize::from(access.is_optional);
            let parts = tuple.elems.iter().zip(parts).skip(skipped);
            let parts = parts.filter_map(|(name, part)| {
                let name = bindings::variable_of(name)?.clone();
                Some((name, Fact::List(part.of_size(slice.size)?, Form::Slice)))
            });
            Some(parts.collect())
        };
        parts().unwrap_or_default()
    }

    /// Finds the variables in a pattern, after the pattern has introduced them.
    pub fn named(&self, parts: Vec<(Ident, Fact)>) -> Vec<Named> {
        let named = parts.into_iter().filter_map(|(name, fact)| {
            let position = self.bindings.position_of(&name)?;
            Some(Named {
                name,
                fact,
                position,
            })
        });
        named.collect()
    }

    /// Returns the statements that introduce the variables next to these.
    ///
    /// They have to be the first ones in the scope of the pattern.
    pub fn measure(&mut self, named: Vec<Named>) -> Vec<Stmt> {
        let mut statements = Vec::new();
        for Named {
            name,
            fact,
            position,
        } in named
        {
            if self.bindings.position_of(&name) == Some(position) {
                statements.push(self.learn(&name, fact, None));
            }
        }
        statements
    }

    /// Records what the last variable with this name says about a length, and returns the statement that
    /// introduces the variable next to it. `source` is the one next to the variable with the same length.
    pub fn learn(&mut self, name: &Ident, fact: Fact, source: Option<Companion>) -> Stmt {
        let span = name.span();
        let length = match fact {
            Fact::List(size, form) => self.length(
                &Measured {
                    size,
                    form,
                    companion: source,
                },
                span,
            ),
            Fact::Length(size) => self.length(
                &Measured {
                    size,
                    form: Form::Slice,
                    companion: source,
                },
                span,
            ),
            Fact::Predicate(number) => Self::number(number, span),
        };
        self.bindings.learn(name, fact);
        bindings::alias(name, &length)
    }

    /// Describes that the function only continues if a slice has enough elements.
    fn need(&mut self, size: Size, required: u64) {
        match size.reaches(required) {
            Condition::Reaches { slice, length } if length > 0 => {
                self.push(Kind::Require { slice, length });
            }
            Condition::Known(false) => self.push(Kind::Diverge),
            _ => {}
        }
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
        self.prove_literal(bounds.required);
        self.verify(&mut index.index, &measured);
        self.need(measured.size, bounds.required);
    }
}

/// The pattern that decides what a value looks like, without a guard and parentheses.
fn without_guard(pattern: &Pat) -> &Pat {
    match pattern {
        Pat::Guard(pattern) => without_guard(&pattern.pat),
        Pat::Paren(pattern) => without_guard(&pattern.pat),
        _ => pattern,
    }
}

#[cfg(test)]
mod tests {
    use syn::parse_quote;

    use super::*;

    /// The result of a condition for a slice with this length, if the macro understands it.
    fn is_true(condition: &Expr, length: u64) -> Option<bool> {
        fn evaluate(condition: &Condition) -> bool {
            match condition {
                Condition::Known(is_true) => *is_true,
                Condition::Not(condition) => !evaluate(condition),
                Condition::And(left, right) => evaluate(left) && evaluate(right),
                _ => unreachable!("the length is known"),
            }
        }
        let (comparison, is_opposite) = Comparison::of(condition)?;
        let condition = comparison.of_size(Size::Constant(length));
        Some(evaluate(&condition) != is_opposite)
    }

    #[test]
    #[expect(clippy::len_zero, reason = "these are the comparisons to test")]
    fn comparisons_with_literals_mean_what_they_say() {
        macro_rules! conditions {
            ($items:ident => $($condition:expr),* $(,)?) => {
                $({
                    let condition: Expr = parse_quote!($condition);
                    for length in 0..6_usize {
                        let elements = vec![(); length];
                        let $items = &elements[..];
                        let expected = $condition;
                        assert_eq!(is_true(&condition, length as u64), Some(expected));
                    }
                })*
            };
        }
        conditions!(items =>
            items.is_empty(),
            items.len() == 0,
            items.len() != 2,
            items.len() < 3,
            items.len() <= 3,
            items.len() > 3,
            items.len() >= 3_usize,
            2 == items.len(),
            2 != items.len(),
            0 < items.len(),
            (4) <= (items.len()),
            1 > items.len(),
            0x4 >= items.len(),
        );
    }

    #[test]
    fn other_conditions_are_unknown() {
        let conditions: [Expr; 8] = [
            parse_quote!(items.len() > limit),
            parse_quote!(items.len() == others.len()),
            parse_quote!(items.len() + 1 > 2),
            parse_quote!(items.len() > 1_u8),
            parse_quote!(items.len() % 2),
            parse_quote!(items.iter().is_empty(1)),
            parse_quote!(items.len() > 1_000_000_000_000_000_000),
            parse_quote!(items.capacity() > 1),
        ];
        for condition in conditions {
            assert!(is_true(&condition, 1).is_none());
        }
    }

    #[test]
    fn a_part_is_as_long_as_its_bounds_say() {
        let parts = |index: Expr| {
            let bounds = Bounds::of(&index)?;
            let size = bounds.part.map(|part| {
                let size = part.of_size(Size::Constant(9));
                size.map(|size| match size {
                    Size::Constant(length) => length,
                    Size::Slice { .. } => unreachable!("the whole length is known"),
                })
            });
            Some((bounds.required, size.flatten()))
        };
        assert_eq!(parts(parse_quote!(..)), Some((0, Some(9))));
        assert_eq!(parts(parse_quote!(2..)), Some((2, Some(7))));
        assert_eq!(parts(parse_quote!(..3)), Some((3, Some(3))));
        assert_eq!(parts(parse_quote!(..=3)), Some((4, Some(4))));
        assert_eq!(parts(parse_quote!(1..3)), Some((3, Some(2))));
        assert_eq!(parts(parse_quote!(4)), Some((5, None)));
        assert_eq!(parts(parse_quote!(3..1)), None);
        assert_eq!(parts(parse_quote!(start..)), None);
        assert_eq!(parts(parse_quote!(..items.len())), None);
    }
}
