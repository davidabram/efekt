//! Parses how often something occurs, as in `2 * items.len() + 1`.

use proc_macro2::{Literal, Span, TokenStream};
use quote::{ToTokens, quote, quote_spanned};
use syn::ext::IdentExt;
use syn::parse::{Parse, ParseStream};
use syn::spanned::Spanned;
use syn::{BinOp, Error, Expr, ExprMethodCall, ExprPath, Ident, Lit, LitInt};

use crate::tokens;

/// A number that can depend on the lengths of parameters.
///
/// Equal numbers have the same parts, however they are written: each length is listed once, and only if
/// it counts.
#[derive(Clone)]
pub struct Number {
    pub constant: u64,
    pub lengths: Vec<Length>,
    pub span: Span,
}

/// How often the length of a parameter counts.
#[derive(Clone)]
pub struct Length {
    pub parameter: Ident,
    pub factor: u64,
}

impl Length {
    /// Whether this is about a parameter with a certain name.
    pub fn is_of(&self, parameter: &Ident) -> bool {
        is_same(&self.parameter, parameter)
    }
}

const EXPECTED: &str = "expected a number, `items.len()` for a parameter `items: &[T]`, or sums and \
                        products of them, as in `2 * items.len() + 1`";

impl Number {
    pub const fn constant(constant: u64, span: Span) -> Self {
        Self {
            constant,
            lengths: Vec::new(),
            span,
        }
    }

    fn of(expression: &Expr) -> syn::Result<Self> {
        let span = expression.span();
        let unsupported = |message: &str| Err(Error::new_spanned(expression, message));
        match expression {
            Expr::Group(group) if group.attrs.is_empty() => Self::of(&group.expr),
            Expr::Paren(parentheses) if parentheses.attrs.is_empty() => Self::of(&parentheses.expr),
            Expr::Lit(literal) if literal.attrs.is_empty() => match &literal.lit {
                Lit::Int(literal) => Self::literal(literal),
                _ => unsupported(EXPECTED),
            },
            Expr::Binary(operation) if operation.attrs.is_empty() => {
                let (left, right) = (Self::of(&operation.left)?, Self::of(&operation.right)?);
                let result = match operation.op {
                    BinOp::Add(_) => left.add(&right, span),
                    BinOp::Mul(_) if right.lengths.is_empty() => {
                        left.multiply(right.constant, span)
                    }
                    BinOp::Mul(_) if left.lengths.is_empty() => right.multiply(left.constant, span),
                    BinOp::Mul(_) => {
                        return unsupported(
                            "the product of two lengths is not supported; use `unlimited`, or `at_least` \
                             with a number that has no such product",
                        );
                    }
                    _ => {
                        let message = format!(
                            "`{}` is not supported in a number of occurrences; only `+` and `*` are",
                            operation.op.to_token_stream(),
                        );
                        return Err(Error::new_spanned(operation.op, message));
                    }
                };
                result.ok_or_else(|| Error::new_spanned(expression, "this number is too large"))
            }
            Expr::MethodCall(call) if call.attrs.is_empty() => match length_of(call) {
                Some(Expr::Path(path)) if path.path.get_ident().is_some() => {
                    let parameter = path.path.require_ident()?.clone();
                    Ok(Self {
                        constant: 0,
                        lengths: vec![Length {
                            parameter,
                            factor: 1,
                        }],
                        span,
                    })
                }
                Some(receiver) => Err(Error::new_spanned(
                    receiver,
                    "only the length of a parameter is supported, as in `items.len()`",
                )),
                None => Err(Error::new_spanned(
                    &call.method,
                    "the only method that a number of occurrences can contain is `len()` of a slice",
                )),
            },
            Expr::Path(ExprPath { path, .. }) if path.get_ident().is_some() => {
                let name = path.to_token_stream();
                let message = format!(
                    "a number of occurrences cannot depend on the value of `{name}`; {EXPECTED}"
                );
                Err(Error::new_spanned(expression, message))
            }
            _ => unsupported(EXPECTED),
        }
    }

    fn literal(literal: &LitInt) -> syn::Result<Self> {
        if !literal.suffix().is_empty() {
            return Err(Error::new(
                literal.span(),
                "expected an integer literal without a suffix",
            ));
        }
        let value = literal
            .base10_parse()
            .map_err(|_| Error::new(literal.span(), "this number is too large"))?;
        Ok(Self::constant(value, literal.span()))
    }

    fn add(mut self, other: &Self, span: Span) -> Option<Self> {
        self.constant = self.constant.checked_add(other.constant)?;
        for Length { parameter, factor } in &other.lengths {
            match self
                .lengths
                .iter_mut()
                .find(|length| length.is_of(parameter))
            {
                Some(length) => length.factor = length.factor.checked_add(*factor)?,
                None => self.lengths.push(Length {
                    parameter: parameter.clone(),
                    factor: *factor,
                }),
            }
        }
        Some(Self { span, ..self })
    }

    fn multiply(mut self, number: u64, span: Span) -> Option<Self> {
        self.constant = self.constant.checked_mul(number)?;
        for length in &mut self.lengths {
            length.factor = length.factor.checked_mul(number)?;
        }
        self.lengths.retain(|length| length.factor != 0);
        Some(Self { span, ..self })
    }

    /// How often the length of a parameter counts.
    pub fn factor(&self, parameter: &Ident) -> u64 {
        let length = self.lengths.iter().find(|length| length.is_of(parameter));
        length.map_or(0, |length| length.factor)
    }

    /// Whether this number is at most another one, whatever the lengths are.
    pub fn is_at_most(&self, other: &Self) -> bool {
        let is_covered = |length: &Length| length.factor <= other.factor(&length.parameter);
        self.constant <= other.constant && self.lengths.iter().all(is_covered)
    }

    /// The same number if each length is the sum of a number and another length. `assume` returns the number, and
    /// whether the other length can be anything but 0.
    ///
    /// Returns nothing if a number is too large.
    pub fn assume(&self, assume: &dyn Fn(&Ident) -> (u64, bool)) -> Option<Self> {
        let mut number = self.clone();
        for length in &mut number.lengths {
            let (constant, is_open) = assume(&length.parameter);
            let constant = length.factor.checked_mul(constant)?;
            number.constant = number.constant.checked_add(constant)?;
            if !is_open {
                length.factor = 0;
            }
        }
        Some(number)
    }

    /// Returns the number as a type. `symbols` are the types for all lengths that can occur.
    pub fn to_type(&self, symbols: &[(Ident, TokenStream)]) -> TokenStream {
        let span = self.span.resolved_at(Span::call_site());
        let constant = digits(self.constant, span);
        if self.lengths.is_empty() {
            return constant;
        }
        let terms = terms(symbols, |parameter| self.factor(parameter), span);
        quote_spanned!(span=> ::efekt::grade::Linear<#constant, #terms>)
    }
}

/// Whether two names are the same, however they are written.
pub fn is_same(name: &Ident, other: &Ident) -> bool {
    name.unraw() == other.unraw()
}

/// Lists how often each length counts, as a type.
pub fn terms(
    symbols: &[(Ident, TokenStream)],
    factor: impl Fn(&Ident) -> u64,
    span: Span,
) -> TokenStream {
    let rest = TokenStream::new();
    let terms = symbols.iter().rfold(rest, |rest, (parameter, symbol)| {
        let factor = digits(factor(parameter), span);
        let separator = (!rest.is_empty()).then(|| quote_spanned!(span=> ,));
        quote_spanned!(span=> ::efekt::grade::Each<#symbol, #factor #separator #rest>)
    });
    if terms.is_empty() { quote!(()) } else { terms }
}

/// The value whose length a call of `len` returns.
pub fn length_of(call: &ExprMethodCall) -> Option<&Expr> {
    receiver_of(call, "len")
}

/// The value of which a method without arguments is called, if the method has this name.
pub fn receiver_of<'a>(call: &'a ExprMethodCall, method: &str) -> Option<&'a Expr> {
    let is_plain = call.attrs.is_empty() && call.turbofish.is_none() && call.args.is_empty();
    (is_plain && call.method == method).then_some(&*call.receiver)
}

impl Parse for Number {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        Self::of(&input.parse()?)
    }
}

/// Returns a number as a type, such as `Times<2, Times<1>>` for 12.
pub fn digits(value: u64, span: Span) -> TokenStream {
    let digits = value.to_string();
    let mut number = Vec::new();
    for (index, digit) in digits.bytes().rev().enumerate() {
        if index > 0 {
            number.push(tokens::punct(',', span));
        }
        tokens::path(&mut number, &["efekt", "grade", "Times"], span);
        number.push(tokens::punct('<', span));
        number.push(Literal::u8_unsuffixed(digit - b'0').into());
    }
    number.extend(digits.bytes().map(|_| tokens::punct('>', span)));
    number.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::environment::compact;

    fn number(expression: TokenStream) -> syn::Result<Number> {
        syn::parse2(expression)
    }

    fn rendered(expression: TokenStream) -> String {
        let symbols = ["items", "orders"].map(|name| {
            let name = Ident::new(name, Span::call_site());
            (name.clone(), name.to_token_stream())
        });
        let number = number(expression).expect("a number");
        compact(number.to_type(&symbols)).replace("::efekt::grade::", "")
    }

    #[test]
    fn equal_numbers_have_the_same_type() {
        let groups: [(&[TokenStream], &str); 6] = [
            (
                &[
                    quote!(items.len() * 2),
                    quote!(2 * items.len()),
                    quote!(items.len() + items.len()),
                    quote!((items.len()) * (1 + 1)),
                    quote!(r#items.len() * 2 + 0),
                    quote!(items.len() * 2 + orders.len() * 0),
                ],
                "Linear<Times<0>,Each<items,Times<2>,Each<orders,Times<0>>>>",
            ),
            (
                &[
                    quote!(items.len() + 2 + 3),
                    quote!(5 + items.len()),
                    quote!(2 + items.len() + 3),
                ],
                "Linear<Times<5>,Each<items,Times<1>,Each<orders,Times<0>>>>",
            ),
            (
                &[
                    quote!(2 * (items.len() + 3 * orders.len() + 1)),
                    quote!(orders.len() * 6 + items.len() * 2 + 2),
                ],
                "Linear<Times<2>,Each<items,Times<2>,Each<orders,Times<6>>>>",
            ),
            (&[quote!(items.len() * 0), quote!(0)], "Times<0>"),
            (&[quote!(2 * 3 + 6), quote!(12)], "Times<2,Times<1>>"),
            (
                &[quote!(items.len() * 1_000_000)],
                "Linear<Times<0>,Each<items,Times<0,Times<0,Times<0,Times<0,Times<0,Times<0,Times<1>>>>>>>,\
                 Each<orders,Times<0>>>>",
            ),
        ];
        for (expressions, expected) in groups {
            for expression in expressions {
                assert_eq!(rendered(expression.clone()), expected, "{expression}");
            }
        }
    }

    #[test]
    fn numbers_are_compared_for_all_lengths() {
        let is_at_most = |left, right| {
            let [left, right] = [left, right].map(|side| number(side).expect("a number"));
            left.is_at_most(&right)
        };
        assert!(is_at_most(quote!(items.len()), quote!(items.len() + 1)));
        assert!(is_at_most(quote!(items.len()), quote!(2 * items.len())));
        assert!(is_at_most(quote!(0), quote!(items.len())));
        assert!(!is_at_most(quote!(1), quote!(items.len())));
        assert!(!is_at_most(quote!(items.len() + 1), quote!(items.len())));
        assert!(!is_at_most(quote!(items.len()), quote!(orders.len())));
        assert!(!is_at_most(quote!(items.len()), quote!(9)));
    }

    #[test]
    fn unsupported_numbers_are_explained() {
        for (expression, expected) in [
            (quote!(-1), EXPECTED),
            (quote!(1.0), EXPECTED),
            (quote!(count(items)), EXPECTED),
            (quote!(items.len() as u64), EXPECTED),
            (
                quote!(items.len() - 1),
                "`-` is not supported in a number of occurrences; only `+` and `*` are",
            ),
            (
                quote!(items.len() / 2),
                "`/` is not supported in a number of occurrences; only `+` and `*` are",
            ),
            (
                quote!(items.len() * orders.len()),
                "the product of two lengths is not supported; use `unlimited`, or `at_least` with a number \
                 that has no such product",
            ),
            (
                quote!(items.iter().len()),
                "only the length of a parameter is supported, as in `items.len()`",
            ),
            (
                quote!(items.count()),
                "the only method that a number of occurrences can contain is `len()` of a slice",
            ),
            (
                quote!(items.len(1)),
                "the only method that a number of occurrences can contain is `len()` of a slice",
            ),
            (quote!(1u8), "expected an integer literal without a suffix"),
            (quote!(18446744073709551616), "this number is too large"),
            (quote!(18446744073709551615 + 1), "this number is too large"),
            (
                quote!(items.len() * 18446744073709551615 * 2),
                "this number is too large",
            ),
        ] {
            let error = number(expression.clone()).err().expect("unsupported");
            assert_eq!(error.to_string(), expected, "{expression}");
        }
        let error = number(quote!(limit)).err().expect("unsupported");
        assert!(
            error
                .to_string()
                .contains("cannot depend on the value of `limit`")
        );
    }
}
