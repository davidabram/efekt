//! The variables that connect a body with its description.
//!
//! The body tells them their types, and the description uses these. The borrow checker sees only the body, and
//! the call that creates the variables. This call proves that the labels of each operation are those of the
//! contract at the positions that the description has found.

use std::collections::BTreeMap;

use proc_macro2::{Ident, TokenStream};
use quote::{ToTokens, format_ident, quote};
use syn::Attribute;

use super::Flow;
use super::description::Description;
use super::slices::Size;
use crate::grade::Grade;
use crate::number::Names;
use crate::symbols::{self, Symbols};

/// How many variables a single call creates. A longer list could exceed the recursion limit.
const LENGTH: usize = 16;

/// A variable whose type the compiler infers where the body uses it.
pub struct Slot {
    pub name: Ident,
    /// The `#[cfg]` attributes that apply to its use.
    pub conditions: Vec<Attribute>,
    /// Whether it is for the grade of an operation, and not for the number of iterations of a loop.
    pub is_operation: bool,
}

/// How often the description mentions each operation, by the names of their slots.
#[derive(Default)]
pub struct Mentions(BTreeMap<String, usize>);

impl Mentions {
    fn of(&self, slot: &Ident) -> usize {
        self.0.get(&slot.to_string()).copied().unwrap_or_default()
    }

    /// Returns the slot for another mention of an operation.
    ///
    /// Each of them has one of its own, because a label can be anywhere in a place that is never reached. If
    /// both places shared the slot, the other one could not rely on it.
    pub fn add(&mut self, slot: &Ident) -> Ident {
        let count = self.0.entry(slot.to_string()).or_default();
        *count += 1;
        mention(slot, *count - 1)
    }
}

fn mention(slot: &Ident, index: usize) -> Ident {
    if index == 0 {
        return slot.clone();
    }
    format_ident!("{slot}_{index}")
}

/// Declares the variables that the body and its description use.
pub fn declare(
    contract: &Grade,
    symbols: Option<&Symbols>,
    slots: &[Slot],
    description: Description,
    is_divided: bool,
) -> Flow {
    let Description {
        checks,
        mentions,
        symbols: names,
    } = description;
    let evidence = symbols.map_or_default(Symbols::evidence);
    let lengths = symbols.map_or_default(Symbols::lengths);
    let mut shared: Vec<_> = lengths
        .into_iter()
        .map(|(name, ty)| (name.into_token_stream(), ty))
        .collect();
    let mut conditional = Vec::new();
    let mut skipped = TokenStream::new();
    for Slot {
        name,
        conditions,
        is_operation,
    } in slots
    {
        let count = mentions.of(name);
        if *is_operation && count == 0 {
            skipped.extend(quote!(#(#conditions)* ::efekt::__private::skipped(#name);));
        }
        let mut variable = (name.to_token_stream(), quote!(_));
        if count > 1 {
            let others = (1..count).map(|index| {
                let ty = quote!(::efekt::__private::Slot<_, _>);
                (mention(name, index).into_token_stream(), ty)
            });
            let others = others.rev().reduce(|(others, types), (other, ty)| {
                (quote!((#other, #others)), quote!((#ty, #types)))
            });
            let (others, types) = others.unwrap_or_default();
            variable = (quote!((#name, #others)), quote!((_, #types)));
        }
        if conditions.is_empty() {
            shared.push(variable);
        } else {
            conditional.push((conditions, [variable]));
        }
    }
    let slot = symbols::contract();
    let (first, others) = shared.split_at(shared.len().min(LENGTH));
    let (variables, types) = list(first);
    let others = others.chunks(LENGTH).map(|variables| (&[][..], variables));
    let conditional = conditional
        .iter()
        .map(|(conditions, variables)| (conditions.as_slice(), variables.as_slice()));
    let others = others.chain(conditional).map(|(conditions, variables)| {
        let (variables, types) = list(variables);
        quote! {
            #(#conditions)*
            let #variables = ::efekt::__private::link::<_, #types>(#slot);
        }
    });
    let first = if let Some(symbols) = symbols {
        let contract = symbols.contract(contract);
        quote!(let (#slot, #variables) = ::efekt::__private::restated::<#contract, #types, _>(#slot);)
    } else {
        let contract = contract.to_type(Names {
            symbols: &[],
            has_constants: true,
        });
        quote!(let #variables = ::efekt::__private::link::<#contract, #types>(#slot);)
    };
    let slices = symbols.filter(|_| is_divided).into_iter();
    let slices = slices.flat_map(Symbols::names).enumerate();
    let slices = slices.map(|(slice, name)| {
        let (slice, length) = (Size::of(slice), symbols::length(name));
        quote!(let #slice = #length;)
    });
    Flow {
        plain: None,
        slots: quote! {
            #first
            #(#others)*
            #(#slices)*
        },
        checks: quote!(#checks #skipped #evidence),
        symbols: names,
    }
}

/// Turns variables into a pattern and its type.
fn list(variables: &[(TokenStream, TokenStream)]) -> (TokenStream, TokenStream) {
    let list = |part: fn(&(TokenStream, TokenStream)) -> &TokenStream| {
        let parts = variables.iter().map(part);
        parts.rfold(quote!(()), |rest, part| quote!((#part, #rest)))
    };
    (list(|(pattern, _)| pattern), list(|(_, ty)| ty))
}
