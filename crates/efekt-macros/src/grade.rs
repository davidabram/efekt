//! Parses how often effects occur, as in `Read = exactly(1), Write = at_most(2)`.

use proc_macro2::{Span, TokenStream};
use quote::{ToTokens, quote, quote_spanned};
use syn::parse::{Parse, ParseStream, Parser};
use syn::punctuated::Punctuated;
use syn::spanned::Spanned;
use syn::{Attribute, Error, Expr, Ident, Lit, LitInt, Meta, Path, Token, parenthesized};

/// Turns the arguments of `grade!` into a type.
pub fn expand(tokens: TokenStream) -> TokenStream {
    let grade = Grade::parse_contract.parse2(tokens);
    let grade = grade.and_then(Grade::complete);
    grade.map_or_else(Error::into_compile_error, Grade::into_token_stream)
}

/// A list of labels with their bounds.
#[derive(Clone, Default)]
pub struct Grade {
    /// The labels whose bounds do not depend on the outcome.
    entries: Vec<Entry>,
    /// The labels in `on_ok(...)`.
    success: Option<Outcome>,
    /// The labels in `on_err(...)`.
    failure: Option<Outcome>,
}

/// The labels and bounds that apply to one outcome.
#[derive(Clone)]
struct Outcome {
    span: Span,
    entries: Vec<Entry>,
}

impl Outcome {
    /// The bound of a label.
    fn find(&self, label: &Path) -> Option<&Bound> {
        let name = name(label);
        let mut entries = self.entries.iter();
        let entry = entries.find(|entry| self::name(&entry.label) == name)?;
        Some(&entry.bound)
    }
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
    /// The bounds for a success and for an error.
    OnOutcome(Box<Self>, Box<Self>),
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
            let part = list.parse_args_with(parse)?;
            grade.get_or_insert_default().merge(part)?;
        }
        grade.map(Self::complete).transpose()
    }

    /// Whether the grade has no labels.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Whether the grade makes a difference between a success and an error.
    pub fn is_by_outcome(&self) -> bool {
        self.success.is_some()
    }

    /// Whether skipping an operation can only help satisfy the contract.
    pub fn only_upper_bounds(&self) -> bool {
        fn upper(bound: &Bound) -> bool {
            match bound {
                Bound::AtMost(_) | Bound::Unlimited(_) => true,
                Bound::OnOutcome(ok, err) => upper(ok) && upper(err),
                _ => false,
            }
        }
        self.entries.iter().all(|entry| upper(&entry.bound))
    }

    /// Adds the parts of another attribute.
    fn merge(&mut self, other: Self) -> syn::Result<()> {
        self.entries.extend(other.entries);
        for (name, outcome, other) in [
            ("on_ok", &mut self.success, other.success),
            ("on_err", &mut self.failure, other.failure),
        ] {
            let Some(other) = other else { continue };
            let span = other.span;
            if outcome.replace(other).is_some() {
                let message = format!("`{name}(...)` is listed more than once");
                return Err(Error::new(span, message));
            }
        }
        Ok(())
    }

    /// Checks that everything is stated once, and turns the parts into a single list.
    fn complete(mut self) -> syn::Result<Self> {
        check_labels(&self.entries, &[], "")?;
        let (success, failure) = match (&self.success, &self.failure) {
            (Some(success), Some(failure)) => (success, failure),
            (None, None) => return Ok(self),
            (Some(Outcome { span, .. }), None) => {
                let message = "`on_ok(...)` needs `on_err(...)`, which states what can occur before \
                               an error; `on_err()` allows nothing";
                return Err(Error::new(*span, message));
            }
            (None, Some(Outcome { span, .. })) => {
                let message = "`on_err(...)` needs `on_ok(...)`, which states what occurs for a \
                               success; `on_ok()` allows nothing";
                return Err(Error::new(*span, message));
            }
        };
        let both = "; outside of `on_ok(...)` and `on_err(...)`, a bound applies to both outcomes";
        check_labels(&success.entries, &self.entries, both)?;
        check_labels(&failure.entries, &self.entries, both)?;
        let only_failures = failure.entries.iter();
        let only_failures = only_failures.filter(|entry| success.find(&entry.label).is_none());
        let entries = success.entries.iter().chain(only_failures);
        let entries = entries.map(|Entry { label, .. }| {
            let [success, failure] = [success, failure].map(|outcome| {
                let nothing = || {
                    let span = label.span();
                    Bound::Exactly(Number { value: 0, span })
                };
                Box::new(outcome.find(label).cloned().unwrap_or_else(nothing))
            });
            Entry {
                label: label.clone(),
                bound: Bound::OnOutcome(success, failure),
            }
        });
        let entries: Vec<_> = entries.collect();
        self.entries.extend(entries);
        Ok(self)
    }

    /// `Read = exactly(1), on_ok(Write = exactly(1)), on_err(Write = at_most(1))`
    fn parse_contract(input: ParseStream) -> syn::Result<Self> {
        let mut grade = Self::default();
        while !input.is_empty() {
            let mut part = Self::default();
            let name = input.fork().parse::<Ident>().ok();
            let name = name.filter(|_| input.peek2(syn::token::Paren));
            match name.map(|name| name.to_string()).as_deref() {
                Some("on_ok") => part.success = Some(input.parse()?),
                Some("on_err") => part.failure = Some(input.parse()?),
                _ => part.entries.push(parse_bound(input)?),
            }
            grade.merge(part)?;
            if input.is_empty() {
                break;
            }
            input.parse::<Token![,]>()?;
        }
        Ok(grade)
    }

    /// `Read, Write = 2, Network = at_most(1)`
    fn parse_emissions(input: ParseStream) -> syn::Result<Self> {
        let entries = parse_entries(input, |input| {
            let label: Path = input.parse()?;
            if input.peek(syn::token::Paren)
                && (label.is_ident("on_ok") || label.is_ident("on_err"))
            {
                let message = "`#[emits]` applies to both outcomes, because it states how often a \
                               method attempts an effect; `#[effects]` accepts `on_ok(...)` and \
                               `on_err(...)`";
                return Err(Error::new_spanned(label, message));
            }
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
        })?;
        Ok(Self {
            entries,
            ..Self::default()
        })
    }
}

/// `Read = exactly(1)`
fn parse_bound(input: ParseStream) -> syn::Result<Entry> {
    let label: Path = input.parse()?;
    if !input.peek(Token![=]) {
        let message = match &*name(&label) {
            name @ ("on_ok" | "on_err") => {
                format!(
                    "expected effects, as in `{name}(Read = exactly(1))`; `{name}()` allows none"
                )
            }
            name => format!("expected a bound, as in `{name} = exactly(1)`"),
        };
        return Err(Error::new_spanned(label, message));
    }
    input.parse::<Token![=]>()?;
    let bound = input.parse()?;
    Ok(Entry { label, bound })
}

fn parse_entries(
    input: ParseStream,
    entry: fn(ParseStream) -> syn::Result<Entry>,
) -> syn::Result<Vec<Entry>> {
    let entries = Punctuated::<_, Token![,]>::parse_terminated_with(input, entry)?;
    Ok(entries.into_iter().collect())
}

/// The label as it is written.
fn name(label: &Path) -> String {
    label.to_token_stream().to_string().replace(' ', "")
}

/// Checks that no label is in the list twice, or in `others`.
fn check_labels(entries: &[Entry], others: &[Entry], explanation: &str) -> syn::Result<()> {
    for (index, Entry { label, .. }) in entries.iter().enumerate() {
        let name = name(label);
        let is_same = |other: &Entry| self::name(&other.label) == name;
        let message = if entries[..index].iter().any(is_same) {
            format!("`{name}` is listed more than once")
        } else if others.iter().any(is_same) {
            format!("`{name}` is listed more than once{explanation}")
        } else {
            continue;
        };
        return Err(Error::new_spanned(label, message));
    }
    Ok(())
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

/// `on_ok(Read = exactly(1))`
impl Parse for Outcome {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let name: Ident = input.parse()?;
        let content;
        parenthesized!(content in input);
        Ok(Self {
            span: name.span(),
            entries: parse_entries(&content, parse_bound)?,
        })
    }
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
            Self::OnOutcome(success, failure) => {
                quote!(::efekt::grade::OnOutcome<#success, #failure>)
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
    use syn::parse_quote;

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
        let contract = contract.and_then(Grade::complete);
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

    #[test]
    fn a_contract_can_depend_on_the_outcome() {
        assert_eq!(contract(quote!(on_ok(), on_err())), "()");
        assert_eq!(
            contract(quote!(
                on_err(Read = at_most(1), a::Log = exactly(1)),
                on_ok(Write = unlimited, Read = exactly(1),),
            )),
            "(Occurs<Write,OnOutcome<Unlimited,Exactly<Times<0>>>>,\
             (Occurs<Read,OnOutcome<Exactly<Times<1>>,AtMost<Times<1>>>>,\
             (Occurs<a::Log,OnOutcome<Exactly<Times<0>>,Exactly<Times<1>>>>,())))",
        );
        assert_eq!(
            contract(quote!(
                Read = exactly(1),
                on_ok(Write = exactly(1)),
                on_err()
            )),
            "(Occurs<Read,Exactly<Times<1>>>,\
             (Occurs<Write,OnOutcome<Exactly<Times<1>>,Exactly<Times<0>>>>,()))",
        );
        assert_eq!(
            contract(quote!(on_ok = exactly(1))),
            "(Occurs<on_ok,Exactly<Times<1>>>,())",
        );
    }

    #[test]
    fn attributes_can_share_the_outcomes() {
        let mut attributes = vec![
            parse_quote!(#[effects(on_ok(Read = exactly(1)))]),
            parse_quote!(#[effects(Write = unlimited)]),
            parse_quote!(#[effects(on_err())]),
        ];
        let contract = Grade::take_contract(&mut attributes).unwrap().unwrap();
        assert!(contract.is_by_outcome());
        assert_eq!(
            compact(contract).replace("::efekt::grade::", ""),
            "(Occurs<Write,Unlimited>,\
             (Occurs<Read,OnOutcome<Exactly<Times<1>>,Exactly<Times<0>>>>,()))",
        );
    }

    #[test]
    fn invalid_outcomes_are_explained() {
        let both = "`Read` is listed more than once; outside of `on_ok(...)` and `on_err(...)`, a \
                    bound applies to both outcomes";
        for (tokens, expected) in [
            (
                quote!(on_ok(Read = exactly(1))),
                "`on_ok(...)` needs `on_err(...)`, which states what can occur before an error; \
                 `on_err()` allows nothing",
            ),
            (
                quote!(Read = exactly(1), on_err()),
                "`on_err(...)` needs `on_ok(...)`, which states what occurs for a success; \
                 `on_ok()` allows nothing",
            ),
            (
                quote!(on_ok(), on_err(), on_ok()),
                "`on_ok(...)` is listed more than once",
            ),
            (
                quote!(on_err(), on_ok(), on_err()),
                "`on_err(...)` is listed more than once",
            ),
            (
                quote!(on_ok(Read = exactly(1), Read = at_most(1)), on_err()),
                "`Read` is listed more than once",
            ),
            (
                quote!(Read = exactly(1), on_ok(Read = exactly(1)), on_err()),
                both,
            ),
            (
                quote!(on_ok(), on_err(Read = exactly(1)), Read = exactly(1)),
                both,
            ),
            (
                quote!(on_ok, on_err()),
                "expected effects, as in `on_ok(Read = exactly(1))`; `on_ok()` allows none",
            ),
            (
                quote!(on_ok(on_ok()), on_err()),
                "expected effects, as in `on_ok(Read = exactly(1))`; `on_ok()` allows none",
            ),
            (
                quote!(on_ok(Read), on_err()),
                "expected a bound, as in `Read = exactly(1)`",
            ),
        ] {
            assert_eq!(message(tokens.clone()), expected, "{tokens}");
        }
        let emissions = Grade::parse_emissions.parse2(quote!(on_ok(Read), on_err()));
        assert_eq!(
            emissions.err().expect("invalid").to_string(),
            "`#[emits]` applies to both outcomes, because it states how often a method attempts an \
             effect; `#[effects]` accepts `on_ok(...)` and `on_err(...)`",
        );
    }
}
