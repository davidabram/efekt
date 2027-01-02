//! Finds out how often a `for` runs its body.
//!
//! This works for ranges of integers whose limits are literals or constants, and for arrays that list
//! their elements. A macro does not know what a name refers to. But a name that no pattern of the
//! function introduces cannot be a variable, so it refers to a constant or a static, which the compiler
//! then evaluates. If that were wrong, the generated code would not compile.

use std::collections::BTreeSet;

use proc_macro2::{Ident, Span, TokenStream, TokenTree};
use quote::ToTokens;
use syn::ext::IdentExt;
use syn::visit_mut::{self, VisitMut};
use syn::{
    BinOp, Block, Expr, ExprLit, ExprPath, GenericParam, Lit, Pat, PatIdent, RangeLimits,
    Signature, StmtMacro, Type, UnOp, parse_quote_spanned,
};

use super::adapters::{Chain, Selection, Window};
use super::slices::{Operand, Size};
use crate::{invocation, names, number};

/// Names that can refer to something that only exists at runtime.
#[derive(Default)]
pub struct Variables(BTreeSet<String>);

impl Variables {
    /// Finds the variables and generic parameters of a function. `environment` is one more variable.
    pub fn of(signature: &mut Signature, body: &mut Block, environment: &Ident) -> Self {
        let mut variables = Self::default();
        variables.insert(environment);
        for parameter in &signature.generics.params {
            match parameter {
                GenericParam::Const(parameter) => variables.insert(&parameter.ident),
                GenericParam::Type(parameter) => variables.insert(&parameter.ident),
                GenericParam::Lifetime(_) => {}
            }
        }
        variables.visit_signature_mut(signature);
        variables.visit_block_mut(body);
        variables
    }

    /// Whether a path certainly refers to an item, and not to a variable.
    pub fn is_item(&self, path: &ExprPath) -> bool {
        let name = path.path.get_ident().filter(|_| path.qself.is_none());
        path.attrs.is_empty()
            && name
                .is_none_or(|name| *name != "self" && !self.0.contains(&name.unraw().to_string()))
    }

    /// Whether the compiler can evaluate the argument of an adapter.
    ///
    /// A name such as `N` is more often a parameter of the `impl` around the function, which the macro does not see
    /// and which no constant can use. So it is not followed, and the program still compiles.
    pub fn is_constant(&self, expression: &Expr) -> bool {
        let limit = Limit::of(expression, self);
        let is_constant = limit.is_some_and(|limit| limit.value.is_none_or(|value| value >= 0));
        is_constant && !has_short_name(expression.to_token_stream())
    }

    fn insert(&mut self, name: &Ident) {
        self.0.insert(name.unraw().to_string());
    }

    /// Whether a path refers to a constant if it refers to a number.
    fn exclude(&self, path: &ExprPath) -> bool {
        let segments = &path.path.segments;
        let is_plain = path.attrs.is_empty()
            && path.qself.is_none()
            && !path.path.is_ident("self")
            && segments.iter().all(|segment| segment.arguments.is_none());
        let first = segments.first().map(|segment| segment.ident.unraw());
        is_plain
            && first.is_some_and(|first| first != "Self" && !self.0.contains(&first.to_string()))
    }
}

/// Whether an expression contains a name with a single letter.
fn has_short_name(tokens: TokenStream) -> bool {
    tokens.into_iter().any(|token| match token {
        TokenTree::Ident(name) => name.to_string().chars().count() == 1,
        TokenTree::Group(group) => has_short_name(group.stream()),
        TokenTree::Punct(_) | TokenTree::Literal(_) => false,
    })
}

impl VisitMut for Variables {
    fn visit_pat_ident_mut(&mut self, pattern: &mut PatIdent) {
        self.insert(&pattern.ident);
        visit_mut::visit_pat_ident_mut(self, pattern);
    }

    fn visit_pat_mut(&mut self, pattern: &mut Pat) {
        match pattern {
            Pat::Macro(pattern) => self.insert_all(pattern.mac.tokens.clone()),
            Pat::Verbatim(tokens) => self.insert_all(tokens.clone()),
            _ => visit_mut::visit_pat_mut(self, pattern),
        }
    }

    /// A macro can declare variables for the code after it. The names of most constants tell that they are none.
    fn visit_stmt_macro_mut(&mut self, statement: &mut StmtMacro) {
        if !invocation::is_known(&statement.mac.path) {
            let mut mentioned = Self::default();
            mentioned.insert_all(statement.mac.tokens.clone());
            let is_constant = |name: &String| name.starts_with(char::is_uppercase);
            self.0
                .extend(mentioned.0.into_iter().filter(|name| !is_constant(name)));
        }
    }
}

impl Variables {
    fn insert_all(&mut self, tokens: TokenStream) {
        for token in tokens {
            match token {
                TokenTree::Ident(name) => self.insert(&name),
                TokenTree::Group(group) => self.insert_all(group.stream()),
                TokenTree::Punct(_) | TokenTree::Literal(_) => {}
            }
        }
    }
}

/// How often a loop runs its body.
pub enum Count {
    /// The macro knows the number. The other one is the greatest literal in the range.
    Literal(u64, u64),
    /// The compiler has to evaluate the limits of the range.
    Constant {
        limits: Box<[Expr; 2]>,
        is_inclusive: bool,
    },
}

/// The elements of an iterator that a loop visits.
pub enum Elements {
    Window(Window),
    Selection(Selection),
}

/// Greater literals are not used, so that they are always less than the maximum of a type with 64 bits.
const LIMIT: u64 = 1_000_000_000_000_000_000;

/// The number of digits that `efekt::__private::Counted` takes.
const DIGITS: u32 = 10;

impl Count {
    /// Finds out how many elements an iterator has.
    ///
    /// In unsafe code, a name can also refer to a mutable static, which a constant cannot read.
    pub fn of(iterator: &Expr, variables: &Variables, is_unsafe: bool) -> Option<Self> {
        match within_parentheses(iterator) {
            Expr::Array(array) => {
                let is_plain = array
                    .elems
                    .iter()
                    .all(|element| super::attributes(element).is_empty());
                is_plain.then(|| Self::Literal(array.elems.len() as u64, 0))
            }
            Expr::Range(range) => {
                let start = Limit::of(range.start.as_deref()?, variables)?;
                let end = Limit::of(range.end.as_deref()?, variables)?;
                let is_inclusive = matches!(range.limits, RangeLimits::Closed(_));
                let (Some(first), Some(last)) = (start.value, end.value) else {
                    let is_known = !is_unsafe && (start.has_literal || end.has_literal);
                    let limits = [range.start.as_deref()?, range.end.as_deref()?];
                    return is_known.then(|| Self::Constant {
                        limits: Box::new(limits.map(Expr::clone)),
                        is_inclusive,
                    });
                };
                let count = last - first + i128::from(is_inclusive);
                let greatest = start.greatest.max(end.greatest);
                Some(Self::Literal(u64::try_from(count.max(0)).ok()?, greatest))
            }
            _ => None,
        }
    }

    /// The elements of an iterator that remain with these adapters, if their number is certain.
    pub fn adapted(self, chain: &Chain) -> Option<(Self, Elements)> {
        let size = match &self {
            Self::Literal(count, _) => Some(Size::Constant(*count)),
            Self::Constant { .. } => None,
        };
        let elements = match chain.window(size) {
            Some(window) if size.is_some() || window == Window::of(None) => {
                Elements::Window(window)
            }
            None if size.is_some() => Elements::Selection(chain.selection()?),
            _ => return None,
        };
        Some((self, elements))
    }

    /// Returns an iterator that puts the number of these elements of it into the slot.
    ///
    /// This is no [`Expr::Verbatim`], because the function would then need a future within its future.
    pub fn wrap(&self, iterator: &Expr, elements: &Elements, slot: &Ident) -> Expr {
        let first = iterator.to_token_stream().into_iter().next();
        let span = first.map_or_else(Span::call_site, |token| token.span());
        let span = span.resolved_at(Span::call_site());
        let (limits, is_inclusive) = match self {
            Self::Literal(count, greatest) => {
                let greatest = number::digits(*greatest, span);
                let count = match elements {
                    Elements::Window(window) => window.repetitions(*count),
                    Elements::Selection(selection) => selection.repetitions(*count),
                };
                return parse_quote_spanned! {span=>
                    ::efekt::__private::counted::<#count, #greatest, _>(#iterator, #slot)
                };
            }
            Self::Constant {
                limits,
                is_inclusive,
            } => (limits, is_inclusive),
        };
        let [least, greatest] = &**limits;
        let (first, second) = (names::variable("start", span), names::variable("end", span));
        let extra = u128::from(*is_inclusive);
        let positions = 0..DIGITS;
        let zero = number::digits(0, span);
        parse_quote_spanned! {span=>
            {
                const __EFEKT_ITERATIONS: u128 = {
                    let [#first, #second] = [#least, #greatest];
                    if #first <= #second {
                        (#second.abs_diff(#first) as u128).saturating_add(#extra)
                    } else {
                        0
                    }
                };
                ::efekt::__private::counted::<
                    ::efekt::__private::Counted<
                        #({ ::efekt::__private::digit(__EFEKT_ITERATIONS, #positions) },)*
                    >,
                    #zero,
                    _,
                >(#iterator, #slot)
            }
        }
    }
}

/// The slice that an iterator visits once: `items`, `&items[1..]`, `items.iter()` or `0..items.len()`. The flag
/// tells whether this is an iterator already, and not only something with elements.
///
/// The type of the variable decides whether that is true, and `efekt::__private::iterated` only accepts the
/// right types. Other ranges are left out, because `items.len() + 1` can overflow.
pub fn slice_of(iterator: &Expr) -> Option<(Operand<'_>, bool)> {
    match within_parentheses(iterator) {
        slice @ (Expr::Path(_) | Expr::Reference(_)) => Some((Operand::Slice(slice), false)),
        slice @ Expr::MethodCall(call) => Some(match number::receiver_of(call, "iter") {
            Some(slice) => (Operand::Slice(slice), true),
            None => (Operand::Slice(slice), false),
        }),
        Expr::Range(range) if range.attrs.is_empty() => {
            let is_first = matches!(
                within_parentheses(range.start.as_deref()?),
                Expr::Lit(ExprLit { attrs, lit: Lit::Int(literal) })
                    if attrs.is_empty() && literal.base10_parse::<u8>().is_ok_and(|first| first == 0)
            );
            let is_half_open = matches!(range.limits, RangeLimits::HalfOpen(_));
            let length = Operand::of(range.end.as_deref()?)?;
            (is_first && is_half_open).then_some((length, true))
        }
        _ => None,
    }
}

/// Whether an iterator is a range, and not something else for which a [`Count`] exists.
pub fn is_range(iterator: &Expr) -> bool {
    matches!(within_parentheses(iterator), Expr::Range(_))
}

/// The beginning or the end of a range.
struct Limit {
    /// The value, unless it depends on a constant.
    value: Option<i128>,
    /// The greatest number in the calculation, without its sign.
    greatest: u64,
    /// Whether the calculation contains a literal, which shows that the range consists of integers.
    has_literal: bool,
}

impl Limit {
    fn of(expression: &Expr, variables: &Variables) -> Option<Self> {
        if let Expr::Unary(operation) = within_parentheses(expression)
            && matches!(operation.op, UnOp::Neg(_))
            && operation.attrs.is_empty()
        {
            let limit = Self::positive(&operation.expr, variables)?;
            let value = limit.value.map(|value| -value);
            let least = limit.value.map_or(0, |value| value - 1);
            let greatest = match within_parentheses(&operation.expr) {
                Expr::Lit(_) => u64::try_from(least).unwrap_or(0),
                _ => limit.greatest,
            };
            return Some(Self {
                value,
                greatest,
                ..limit
            });
        }
        Self::positive(expression, variables)
    }

    /// Evaluates a calculation in which no result is negative, so that it does not depend on the type.
    fn positive(expression: &Expr, variables: &Variables) -> Option<Self> {
        match within_parentheses(expression) {
            Expr::Lit(ExprLit {
                attrs,
                lit: Lit::Int(literal),
            }) if attrs.is_empty() => {
                let value: u64 = literal.base10_parse().ok()?;
                if value >= LIMIT {
                    return None;
                }
                Some(Self {
                    value: Some(value.into()),
                    greatest: value,
                    has_literal: true,
                })
            }
            Expr::Path(path) if variables.exclude(path) => Some(Self {
                value: None,
                greatest: 0,
                has_literal: false,
            }),
            Expr::Cast(cast) if cast.attrs.is_empty() && is_integer(&cast.ty) => {
                let limit = Self::positive(&cast.expr, variables)?;
                Some(Self {
                    value: None,
                    ..limit
                })
            }
            Expr::Binary(operation) if operation.attrs.is_empty() => {
                let left = Self::positive(&operation.left, variables)?;
                let right = Self::positive(&operation.right, variables)?;
                let calculate: fn(i128, i128) -> Option<i128> = match operation.op {
                    BinOp::Add(_) => i128::checked_add,
                    BinOp::Sub(_) => i128::checked_sub,
                    BinOp::Mul(_) => i128::checked_mul,
                    BinOp::Div(_) => i128::checked_div,
                    BinOp::Rem(_) => i128::checked_rem,
                    _ => return None,
                };
                let has_literal = left.has_literal || right.has_literal;
                let greatest = left.greatest.max(right.greatest);
                let (Some(first), Some(second)) = (left.value, right.value) else {
                    return Some(Self {
                        value: None,
                        greatest,
                        has_literal,
                    });
                };
                let value = calculate(first, second)?;
                let magnitude = u64::try_from(value).ok().filter(|value| *value < LIMIT)?;
                Some(Self {
                    value: Some(value),
                    greatest: greatest.max(magnitude),
                    has_literal,
                })
            }
            _ => None,
        }
    }
}

fn is_integer(ty: &Type) -> bool {
    let Type::Path(ty) = ty else { return false };
    let names = [
        "u8", "u16", "u32", "u64", "u128", "usize", "i8", "i16", "i32", "i64", "i128", "isize",
    ];
    names.iter().any(|name| ty.path.is_ident(name))
}

pub fn within_parentheses(expression: &Expr) -> &Expr {
    match expression {
        Expr::Paren(inner) if inner.attrs.is_empty() => within_parentheses(&inner.expr),
        Expr::Group(inner) if inner.attrs.is_empty() => within_parentheses(&inner.expr),
        _ => expression,
    }
}

#[cfg(test)]
mod tests {
    use syn::parse_quote;

    use super::*;
    use crate::environment::compact;

    /// Counts the iterations of a loop in a function with many variables.
    fn count(iterator: &Expr) -> Option<Count> {
        let mut signature = parse_quote! {
            fn example<T: Limits, const N: usize>(id: u32, Point { x, y: [first, ..] }: Point)
        };
        let mut body = parse_quote!({
            let r#loop = 1;
            match id {
                matched @ 1.. | (matched, _) => |argument| argument,
            }
            let pattern!(hidden) = 1;
        });
        let environment = parse_quote!(env);
        let variables = Variables::of(&mut signature, &mut body, &environment);
        Count::of(iterator, &variables, false)
    }

    #[test]
    fn literals_are_counted() {
        let cases: [(Expr, u64, u64); 20] = [
            (parse_quote!(0..4), 4, 4),
            (parse_quote!(2..6), 4, 6),
            (parse_quote!(0..=3), 4, 3),
            (parse_quote!(1..=4), 4, 4),
            (parse_quote!(0..0), 0, 0),
            (parse_quote!(5..2), 0, 5),
            (parse_quote!(3..=2), 0, 3),
            (parse_quote!(0usize..4usize), 4, 4),
            (parse_quote!(0u32..4u32), 4, 4),
            (parse_quote!((0..(1_0))), 10, 10),
            (parse_quote!(0..0xff), 255, 255),
            (parse_quote!(0..(2 + 3)), 5, 5),
            (parse_quote!(0..100 / 7 % 4 * 3 - 1), 5, 100),
            (parse_quote!(-2..2), 4, 2),
            (parse_quote!(-128..=-127), 2, 127),
            (parse_quote!(-(100 + 28)..0), 128, 128),
            (parse_quote!(0..1_000_000_000), 1_000_000_000, 1_000_000_000),
            (parse_quote!([a, b, c]), 3, 0),
            (parse_quote!([load(1)]), 1, 0),
            (parse_quote!([]), 0, 0),
        ];
        for (iterator, expected, greatest) in cases {
            let is_right = matches!(
                count(&iterator),
                Some(Count::Literal(count, literal)) if (count, literal) == (expected, greatest)
            );
            assert!(is_right, "{}", compact(iterator));
        }
    }

    #[test]
    fn names_that_are_no_variables_are_constants() {
        let cases: [Expr; 12] = [
            parse_quote!(0..RETRIES),
            parse_quote!(0..lowercase),
            parse_quote!(LEAST..=9),
            parse_quote!(0..self::LIMIT),
            parse_quote!(0..super::limits::LIMIT),
            parse_quote!(0..Settings::LIMIT),
            parse_quote!(0..u8::MAX),
            parse_quote!(0..RETRIES + 1),
            parse_quote!(1..RETRIES * (2 + RETRIES)),
            parse_quote!(0..RETRIES as usize),
            parse_quote!(0..4 as u8),
            parse_quote!(-1..RETRIES),
        ];
        for iterator in cases {
            let is_constant = matches!(count(&iterator), Some(Count::Constant { .. }));
            assert!(is_constant, "{}", compact(iterator));
        }
    }

    #[test]
    fn the_length_of_other_iterators_is_unknown() {
        let cases: [Expr; 43] = [
            parse_quote!(ids),
            parse_quote!(0..id),
            parse_quote!(0..x),
            parse_quote!(0..first),
            parse_quote!(0..r#id),
            parse_quote!(0..r#loop),
            parse_quote!(0..matched),
            parse_quote!(0..argument),
            parse_quote!(0..hidden),
            parse_quote!(0..env),
            parse_quote!(0..self),
            parse_quote!(0..N),
            parse_quote!(0..T::LIMIT),
            parse_quote!(0..Self::LIMIT),
            parse_quote!(0..<Settings as Limits>::LIMIT),
            parse_quote!(0..Settings::<1>::LIMIT),
            parse_quote!(0..RETRIES + id),
            parse_quote!(0..id as u32),
            parse_quote!(0..4 as Alias),
            parse_quote!(0..4 as f32),
            parse_quote!(LEAST..GREATEST),
            parse_quote!(0..),
            parse_quote!(..4),
            parse_quote!(..),
            parse_quote!('a'..'c'),
            parse_quote!('a'..=LAST),
            parse_quote!(0..limit()),
            parse_quote!(0..LIMITS[0]),
            parse_quote!(0..SETTINGS.limit),
            parse_quote!(0..{ 4 }),
            parse_quote!(0..const { 4 }),
            parse_quote!(0..limit!()),
            parse_quote!(0..1 << 4),
            parse_quote!(0..!1),
            parse_quote!(0..4 / 0),
            parse_quote!(0..3 - 4),
            parse_quote!(0..1_000_000_000_000_000_000),
            parse_quote!(0..999_999_999_999_999_999 * 2),
            parse_quote!(0..99999999999999999999999999999999999999999999),
            parse_quote!((0..4).rev()),
            parse_quote!(&[1, 2]),
            parse_quote!([1; 4]),
            parse_quote!([
                #[cfg(any())]
                1
            ]),
        ];
        for iterator in cases {
            assert!(count(&iterator).is_none(), "{}", compact(iterator));
        }
    }

    #[test]
    fn constants_are_not_evaluated_in_unsafe_code() {
        let variables = Variables::default();
        let constant = parse_quote!(0..COUNT);
        assert!(Count::of(&constant, &variables, false).is_some());
        assert!(Count::of(&constant, &variables, true).is_none());
        assert!(Count::of(&parse_quote!(0..4), &variables, true).is_some());
    }

    #[test]
    fn an_iterator_is_wrapped_with_its_length() {
        let wrap = |iterator: Expr| {
            let count = count(&iterator).expect("a known length");
            let elements = Elements::Window(Window::of(None));
            let wrapped = compact(count.wrap(&iterator, &elements, &parse_quote!(slot)));
            wrapped
                .replace("::efekt::__private::", "")
                .replace("::efekt::grade::", "")
        };
        assert_eq!(
            wrap(parse_quote!(0..13)),
            "counted::<Again<Times<2,Times<1>>>,Times<3,Times<1>>,_>(0..13,slot)",
        );
        assert_eq!(
            wrap(parse_quote!(5..2)),
            "counted::<Never,Times<5>,_>(5..2,slot)",
        );
        let constant = wrap(parse_quote!(0..=RETRIES));
        assert!(constant.contains("[__efekt_start,__efekt_end]=[0,RETRIES]"));
        assert!(constant.contains(".saturating_add(1u128)"));
        assert!(
            constant.contains("{digit(__EFEKT_ITERATIONS,9u32)},>,Times<0>,_,>(0..=RETRIES,slot)")
        );
    }
}
