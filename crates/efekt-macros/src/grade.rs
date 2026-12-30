//! Parses how often effects occur, as in `Read = exactly(1), Write = at_most(2)`.

use proc_macro2::{Span, TokenStream};
use quote::{ToTokens, quote, quote_spanned};
use syn::parse::{Parse, ParseStream, Parser};
use syn::punctuated::Punctuated;
use syn::spanned::Spanned;
use syn::{Attribute, Error, Expr, Ident, Lit, LitInt, Meta, Path, Token, parenthesized};

/// Turns the arguments of `grade!` into a type.
pub fn expand(tokens: TokenStream) -> TokenStream {
    Grade::parse_contract
        .parse2(tokens)
        .map_or_else(Error::into_compile_error, Grade::into_token_stream)
}

/// A list of labels with their bounds.
#[derive(Clone, Default)]
pub struct Grade {
    entries: Vec<Entry>,
}

#[derive(Clone)]
struct Entry {
    label: Path,
    bound: Bound,
}

#[derive(Clone)]
enum Bound {
    Exactly(Number),
    AtMost(Number),
    AtLeast(Number),
    Between(Number, Number),
    Unlimited(Span),
}

#[derive(Clone, Copy)]
struct Number {
    value: u64,
    span: Span,
}

impl Grade {
    /// Removes every `#[effects(...)]` from the attributes of a function.
    pub fn take_contract(attributes: &mut Vec<Attribute>) -> syn::Result<Option<Self>> {
        Self::take(
            attributes,
            "effects",
            Self::parse_contract,
            || "expected effects, as in `#[effects(Read = exactly(1))]`; `#[effects()]` allows none",
        )
    }

    /// Removes every `#[emits(...)]` from the attributes of a service method.
    pub fn take_emissions(attributes: &mut Vec<Attribute>) -> syn::Result<Option<Self>> {
        let is_conditional = |attribute: &&Attribute| {
            !attribute.path().is_ident("emits") && contains(&attribute.meta, "emits")
        };
        if let Some(attribute) = attributes.iter().find(is_conditional) {
            let message =
                "`cfg_attr` cannot add `#[emits]`; use `#[cfg]` on two declarations instead";
            return Err(Error::new_spanned(attribute, message));
        }
        Self::take(
            attributes,
            "emits",
            Self::parse_emissions,
            || "expected effects, as in `#[emits(Read)]`; `#[emits()]` states that there are none",
        )
    }

    fn take(
        attributes: &mut Vec<Attribute>,
        name: &str,
        parse: impl Fn(ParseStream) -> syn::Result<Self> + Copy,
        expected: impl Fn() -> &'static str,
    ) -> syn::Result<Option<Self>> {
        let mut grade: Option<Self> = None;
        for attribute in attributes.extract_if(.., |attribute| attribute.path().is_ident(name)) {
            let Meta::List(list) = &attribute.meta else {
                return Err(Error::new_spanned(&attribute.meta, expected()));
            };
            let Self { entries } = list.parse_args_with(parse)?;
            grade.get_or_insert_default().extend(entries)?;
        }
        Ok(grade)
    }

    /// Whether the grade has no labels.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    fn extend(&mut self, entries: impl IntoIterator<Item = Entry>) -> syn::Result<()> {
        for entry in entries {
            let name = |label: &Path| label.to_token_stream().to_string().replace(' ', "");
            let label = name(&entry.label);
            if self.entries.iter().any(|other| name(&other.label) == label) {
                let message = format!("`{label}` is listed more than once");
                return Err(Error::new_spanned(entry.label, message));
            }
            self.entries.push(entry);
        }
        Ok(())
    }

    /// `Read = exactly(1), Write = at_most(2)`
    fn parse_contract(input: ParseStream) -> syn::Result<Self> {
        Self::parse_entries(input, |input| {
            let label: Path = input.parse()?;
            if !input.peek(Token![=]) {
                let name = label.to_token_stream().to_string().replace(' ', "");
                let message = format!("expected a bound, as in `{name} = exactly(1)`");
                return Err(Error::new_spanned(label, message));
            }
            input.parse::<Token![=]>()?;
            let bound = input.parse()?;
            Ok(Entry { label, bound })
        })
    }

    /// `Read, Write = 2, Network = at_most(1)`
    fn parse_emissions(input: ParseStream) -> syn::Result<Self> {
        Self::parse_entries(input, |input| {
            let label: Path = input.parse()?;
            let equals: Option<Token![=]> = input.parse()?;
            let bound = if equals.is_none() {
                let span = label.span();
                Bound::Exactly(Number { value: 1, span })
            } else if input.peek(Lit) {
                Bound::Exactly(input.parse()?)
            } else {
                input.parse()?
            };
            Ok(Entry { label, bound })
        })
    }

    fn parse_entries(
        input: ParseStream,
        entry: fn(ParseStream) -> syn::Result<Entry>,
    ) -> syn::Result<Self> {
        let mut grade = Self::default();
        grade.extend(Punctuated::<_, Token![,]>::parse_terminated_with(
            input, entry,
        )?)?;
        Ok(grade)
    }
}

/// Returns whether an attribute has this name, or is a `cfg_attr` that contains such an attribute.
pub fn contains(attribute: &Meta, name: &str) -> bool {
    let Meta::List(list) = attribute else {
        return attribute.path().is_ident(name);
    };
    if !list.path.is_ident("cfg_attr") {
        return list.path.is_ident(name);
    }
    let attributes = list.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated);
    attributes.is_ok_and(|attributes| attributes.iter().skip(1).any(|meta| contains(meta, name)))
}

impl Parse for Bound {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let expected = "expected `exactly(N)`, `at_most(N)`, `at_least(N)`, `between(M, N)` or \
                        `unlimited`";
        let Ok(name) = input.parse::<Ident>() else {
            return Err(Error::new(input.span(), expected));
        };
        let spelling = name.to_string();
        if spelling == "unlimited" {
            return Ok(Self::Unlimited(name.span()));
        }
        let known = ["exactly", "at_most", "at_least", "between"];
        if !known.contains(&&*spelling) || !input.peek(syn::token::Paren) {
            return Err(Error::new(name.span(), expected));
        }
        let content;
        let parentheses = parenthesized!(content in input);
        let numbers = Punctuated::<Number, Token![,]>::parse_terminated(&content)?;
        match (&*spelling, &*numbers.iter().copied().collect::<Vec<_>>()) {
            ("exactly", &[number]) => Ok(Self::Exactly(number)),
            ("at_most", &[number]) => Ok(Self::AtMost(number)),
            ("at_least", &[number]) => Ok(Self::AtLeast(number)),
            ("between", &[least, greatest]) if least.value <= greatest.value => {
                Ok(Self::Between(least, greatest))
            }
            ("between", &[least, _]) => Err(Error::new(
                least.span,
                "the first number must not be greater than the second one",
            )),
            ("between", _) => Err(Error::new(
                parentheses.span.join(),
                "expected two numbers, as in `between(1, 2)`",
            )),
            _ => Err(Error::new(
                parentheses.span.join(),
                format!("expected one number, as in `{spelling}(1)`"),
            )),
        }
    }
}

impl Parse for Number {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let mut expression: Expr = input.parse()?;
        while let Expr::Group(group) = expression {
            expression = *group.expr;
        }
        let expected = "expected a nonnegative integer literal; counts that depend on values are \
                        not supported";
        let Expr::Lit(literal) = &expression else {
            return Err(Error::new_spanned(expression, expected));
        };
        let Lit::Int(literal) = &literal.lit else {
            return Err(Error::new_spanned(expression, expected));
        };
        Self::from_literal(literal)
    }
}

impl Number {
    fn from_literal(literal: &LitInt) -> syn::Result<Self> {
        if !literal.suffix().is_empty() {
            return Err(Error::new(
                literal.span(),
                "expected an integer literal without a suffix",
            ));
        }
        let value = literal
            .base10_parse()
            .map_err(|_| Error::new(literal.span(), "this number is too large"))?;
        Ok(Self {
            value,
            span: literal.span(),
        })
    }
}

impl ToTokens for Number {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        tokens.extend(number(self.value, self.span.resolved_at(Span::call_site())));
    }
}

/// Returns a number as a type, such as `Times<2, Times<1>>` for 12.
pub fn number(value: u64, span: Span) -> TokenStream {
    let digits = value.to_string();
    digits.bytes().fold(TokenStream::new(), |tens, digit| {
        let digit = proc_macro2::Literal::u8_unsuffixed(digit - b'0');
        let separator = (!tens.is_empty()).then(|| quote_spanned!(span=> ,));
        quote_spanned!(span=> ::efekt::grade::Times<#digit #separator #tens>)
    })
}

impl ToTokens for Bound {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        tokens.extend(match self {
            Self::Exactly(number) => quote!(::efekt::grade::Exactly<#number>),
            Self::AtMost(number) => quote!(::efekt::grade::AtMost<#number>),
            Self::AtLeast(number) => quote!(::efekt::grade::AtLeast<#number>),
            Self::Between(least, greatest) => {
                quote!(::efekt::grade::Between<#least, #greatest>)
            }
            Self::Unlimited(span) => {
                let name = Ident::new("Unlimited", span.resolved_at(Span::call_site()));
                quote!(::efekt::grade::#name)
            }
        });
    }
}

/// `(Occurs<Read, Exactly<Times<1>>>, (Occurs<Write, AtMost<Times<2>>>, ()))`
impl ToTokens for Grade {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        let nothing = quote!(());
        tokens.extend(self.entries.iter().rfold(nothing, |rest, entry| {
            let Entry { label, bound } = entry;
            quote!((::efekt::grade::Occurs<#label, #bound>, #rest))
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::environment::compact;

    fn contract(tokens: TokenStream) -> String {
        compact(expand(tokens)).replace("::efekt::grade::", "")
    }

    fn emissions(tokens: TokenStream) -> String {
        let grade = Grade::parse_emissions.parse2(tokens).ok();
        compact(grade).replace("::efekt::grade::", "")
    }

    fn message(tokens: TokenStream) -> String {
        let contract = Grade::parse_contract.parse2(tokens);
        contract.err().expect("invalid").to_string()
    }

    #[test]
    fn a_contract_is_a_list_of_types() {
        assert_eq!(contract(quote!()), "()");
        assert_eq!(
            contract(quote!(Read = exactly(1), domain::Write = at_most(20),)),
            "(Occurs<Read,Exactly<Times<1>>>,\
             (Occurs<domain::Write,AtMost<Times<0,Times<2>>>>,()))",
        );
        assert_eq!(
            contract(quote!(Read<User> = between(0, 0x10))),
            "(Occurs<Read<User>,Between<Times<0>,Times<6,Times<1>>>>,())",
        );
        assert_eq!(
            contract(quote!(Read = at_least(1_000), Write = unlimited)),
            "(Occurs<Read,AtLeast<Times<0,Times<0,Times<0,Times<1>>>>>>,\
             (Occurs<Write,Unlimited>,()))",
        );
    }

    #[test]
    fn a_label_of_a_primitive_effect_occurs_once_by_default() {
        assert_eq!(emissions(quote!()), "()");
        assert_eq!(
            emissions(quote!(Read, Write = 2, Email = at_most(1))),
            "(Occurs<Read,Exactly<Times<1>>>,(Occurs<Write,Exactly<Times<2>>>,\
             (Occurs<Email,AtMost<Times<1>>>,())))",
        );
    }

    #[test]
    fn invalid_contracts_are_explained() {
        let bound = "expected `exactly(N)`, `at_most(N)`, `at_least(N)`, `between(M, N)` or \
                     `unlimited`";
        let literal = "expected a nonnegative integer literal; counts that depend on values are \
                       not supported";
        for (tokens, expected) in [
            (quote!(Read), "expected a bound, as in `Read = exactly(1)`"),
            (quote!(Read = 1), bound),
            (quote!(Read = twice(1)), bound),
            (quote!(Read = exactly), bound),
            (quote!(Read =), bound),
            (quote!(Read = exactly(-1)), literal),
            (quote!(Read = exactly(1.0)), literal),
            (quote!(Read = exactly(items.len())), literal),
            (
                quote!(Read = exactly(1u8)),
                "expected an integer literal without a suffix",
            ),
            (
                quote!(Read = exactly(18446744073709551616)),
                "this number is too large",
            ),
            (
                quote!(Read = exactly()),
                "expected one number, as in `exactly(1)`",
            ),
            (
                quote!(Read = at_most(1, 2)),
                "expected one number, as in `at_most(1)`",
            ),
            (
                quote!(Read = between(1)),
                "expected two numbers, as in `between(1, 2)`",
            ),
            (
                quote!(Read = between(2, 1)),
                "the first number must not be greater than the second one",
            ),
            (
                quote!(a::Read = exactly(1), a::Read = at_most(1)),
                "`a::Read` is listed more than once",
            ),
        ] {
            assert_eq!(message(tokens.clone()), expected, "{tokens}");
        }
    }
}
