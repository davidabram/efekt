//! The slices whose lengths a contract can depend on.
//!
//! A length is identified by the parameter that it belongs to, never by a name alone:
//!
//! - **In the signature**, by the position of the parameter. The types of all parameters are a part of the
//!   grade, so that a caller can check that the positions are those of the function that it calls.
//! - **In the body**, by a variable next to the parameter, which has the same scope and the same origin. If a
//!   name refers to something else there, the compiler finds another variable or none.

use std::collections::BTreeSet;

use proc_macro2::{Ident, Span, TokenStream};
use quote::{ToTokens, format_ident, quote, quote_spanned};
use syn::ext::IdentExt;
use syn::punctuated::Punctuated;
use syn::spanned::Spanned;
use syn::token::Paren;
use syn::visit_mut::{self, VisitMut};
use syn::{
    Error, Expr, ExprTuple, FnArg, GenericParam, Lifetime, LifetimeParam,
    ParenthesizedGenericArguments, Pat, PatIdent, PatType, Signature, Type, TypeFnPtr,
    TypeImplTrait, TypePath, TypeReference,
};

use crate::flow::{Form, generated_call, named, private};
use crate::grade::Grade;
use crate::number::{Constant, Factor, Names, is_same};
use crate::{capture, names, number};

/// The greatest number of parameters for which `efekt::__private::called` exists.
pub const PARAMETERS: usize = 12;

/// The parameters of a function whose contract depends on the length of at least one of them.
pub struct Symbols {
    /// The types of all parameters, without anything that only parameters can leave out.
    types: Vec<Type>,
    slices: Vec<Slice>,
}

/// A parameter that is a list and that nothing can change.
struct Slice {
    name: Ident,
    form: Form,
    position: usize,
}

impl Symbols {
    /// Finds the slices that the contract depends on, if there are any.
    ///
    /// The return type repeats the types of the parameters, so each of their lifetimes gets a name. If the
    /// function returns something with the only one of them, that gets the same name.
    pub fn of(signature: &mut Signature, contract: &Grade) -> syn::Result<Option<Self>> {
        let lengths = contract.parameters();
        if lengths.is_empty() {
            return Ok(None);
        }
        for parameter in &lengths {
            check_parameter(parameter, signature)?;
        }
        if let Some(parameter) = signature.inputs.iter().nth(PARAMETERS) {
            let message = format!(
                "a function whose contract depends on its arguments can have up to {PARAMETERS} parameters"
            );
            return Err(Error::new_spanned(parameter, message));
        }
        let mut names = NameLifetimes::default();
        let mut symbols = Self {
            types: Vec::new(),
            slices: Vec::new(),
        };
        for (position, input) in signature.inputs.iter_mut().enumerate() {
            let FnArg::Typed(parameter) = input else {
                continue;
            };
            if let Some(attribute) = parameter.attrs.iter().find(|a| capture::is_condition(a)) {
                let message = "a contract that depends on the arguments needs the same parameters in every \
                               compilation; use `#[cfg]` on two functions instead";
                return Err(Error::new_spanned(attribute, message));
            }
            names.visit_type_mut(&mut parameter.ty);
            symbols.types.push((*parameter.ty).clone());
            if let Some((name, form)) = slice(parameter)
                && (form == Form::Slice || lengths.iter().any(|length| is_same(length, name)))
            {
                let name = name.clone();
                symbols.slices.push(Slice {
                    name,
                    form,
                    position,
                });
            }
        }
        let NameLifetimes {
            lifetimes,
            has_others,
            error,
            ..
        } = names;
        if let Some(error) = error {
            return Err(error);
        }
        if let ([lifetime], false) = (&*lifetimes, has_others) {
            let mut names = NameLifetimes {
                only: Some(lifetime.clone()),
                ..NameLifetimes::default()
            };
            names.visit_return_type_mut(&mut signature.output);
        }
        let slices = &symbols.slices;
        let count = |name: &Ident| {
            slices
                .iter()
                .filter(|other| is_same(&other.name, name))
                .count()
        };
        let is_unique: Vec<_> = slices.iter().map(|slice| count(&slice.name) == 1).collect();
        let mut is_unique = is_unique.into_iter();
        symbols.slices.retain(|_| is_unique.next() == Some(true));
        for (index, lifetime) in lifetimes.into_iter().enumerate() {
            let parameter = GenericParam::Lifetime(LifetimeParam::new(lifetime));
            signature.generics.params.insert(index, parameter);
        }
        Ok(Some(symbols))
    }

    /// The names of the slices.
    pub fn names(&self) -> impl Iterator<Item = &Ident> {
        self.slices.iter().map(|slice| &slice.name)
    }

    /// The names of the slices, and what holds their elements.
    pub fn forms(&self) -> impl Iterator<Item = (&Ident, Form)> {
        self.slices.iter().map(|slice| (&slice.name, slice.form))
    }

    /// Requires that all parameters have the types that they seem to have.
    pub fn evidence(&self) -> TokenStream {
        let lists = self.slices.iter().filter(|slice| slice.form != Form::Slice);
        let checks = lists.map(|slice| {
            let ty = &self.types[slice.position];
            let function = quote_spanned!(ty.span()=> ::efekt::__private::is_collection::<#ty>);
            quote!(#function();)
        });
        checks.collect()
    }

    /// The contract as callers see it, in terms of the positions of the arguments.
    pub fn exported(&self, contract: &Grade) -> TokenStream {
        let nothing = || Ident::new("_", Span::call_site());
        let lengths = contract.parameters();
        let is_used = |slice: &&Slice| lengths.iter().any(|length| is_same(length, &slice.name));
        let last = self.slices.iter().rfind(is_used);
        let positions = 0..last.map_or(0, |slice| slice.position + 1);
        let symbols = positions.map(|position| {
            let slice = self.slices.iter().find(|slice| slice.position == position);
            let name = slice.map_or_else(nothing, |slice| slice.name.clone());
            (name, quote!(::efekt::grade::Argument<#position>))
        });
        let contract = contract.to_type(Names {
            symbols: &symbols.collect::<Vec<_>>(),
            has_constants: false,
        });
        let types = &self.types;
        quote!(::efekt::grade::Depends<(#(#types,)*), #contract>)
    }

    /// Whether the contract depends on each of the slices.
    pub fn mentioned(&self, contract: &Grade) -> Vec<bool> {
        let lengths = contract.parameters();
        let is_mentioned = |name| lengths.iter().any(|length| is_same(length, name));
        self.names().map(is_mentioned).collect()
    }

    /// Declares a type for each length. The compiler prints their names, such as `process::items_len`.
    ///
    /// `others` are the names of more of them.
    pub fn types(&self, others: &BTreeSet<Ident>) -> TokenStream {
        let types = self.names().map(symbol);
        let types: BTreeSet<_> = types.chain(others.iter().cloned()).collect();
        let types = types.iter();
        quote!(#(enum #types {})*)
    }

    /// The contract in terms of the types for the lengths.
    pub fn contract(&self, contract: &Grade) -> TokenStream {
        contract.to_type(Names {
            symbols: &self.symbols(),
            has_constants: true,
        })
    }

    /// The variables for the lengths, and their types.
    pub fn lengths(&self) -> Vec<(Ident, TokenStream)> {
        let symbols = self.symbols();
        let lengths = self.names().map(|name| {
            let factor = |other: &Ident| {
                if is_same(other, name) {
                    Factor::ONCE
                } else {
                    Factor::ZERO
                }
            };
            let terms = number::terms(&symbols, factor, Span::call_site());
            (length(name), quote!(::efekt::__private::Length<#terms>))
        });
        lengths.collect()
    }

    fn symbols(&self) -> Vec<(Ident, TokenStream)> {
        let symbols = self
            .names()
            .map(|name| (name.clone(), symbol(name).into_token_stream()));
        symbols.collect()
    }
}

/// Requires that no constant of a contract is a parameter, whose value only exists when the function runs.
pub fn check_constants(constants: &[Constant], signature: &Signature) -> syn::Result<()> {
    for Constant { path, .. } in constants {
        let Some(name) = path.path.get_ident() else {
            continue;
        };
        let is_parameter = |input: &FnArg| match input {
            FnArg::Typed(parameter) => {
                name_of(parameter).is_some_and(|(parameter, _)| is_same(parameter, name))
            }
            FnArg::Receiver(_) => false,
        };
        let is_generic = |parameter: &GenericParam| match parameter {
            GenericParam::Const(parameter) => is_same(&parameter.ident, name),
            _ => false,
        };
        let is_variable = signature.inputs.iter().any(is_parameter)
            || signature.generics.params.iter().any(is_generic);
        if is_variable {
            let message = format!(
                "a number of occurrences cannot depend on the value of `{name}`; only the length of a slice and \
                 constants are known"
            );
            return Err(Error::new_spanned(path, message));
        }
    }
    Ok(())
}

/// The variable that stands for the contract.
pub fn contract() -> Ident {
    names::variable("contract", Span::call_site())
}

/// The type that stands for the length of a slice in the messages of the compiler.
pub fn symbol(slice: &Ident) -> Ident {
    format_ident!("{}_len", slice.unraw(), span = Span::mixed_site())
}

/// The variable that stands for the length of the slice in another variable.
pub fn length(slice: &Ident) -> Ident {
    let span = Span::call_site().resolved_at(slice.span());
    format_ident!("__efekt_length_{}", slice.unraw(), span = span)
}

/// The only name in a pattern, and whether the variable can change.
fn name_of(parameter: &PatType) -> Option<(&Ident, bool)> {
    match &*parameter.pat {
        Pat::Ident(PatIdent {
            by_ref: None,
            subpat: None,
            mutability,
            ident,
            ..
        }) => Some((ident, mutability.is_some())),
        _ => None,
    }
}

/// The name of a parameter that seems to be a list and cannot change.
fn slice(parameter: &PatType) -> Option<(&Ident, Form)> {
    let (name, is_mutable) = name_of(parameter)?;
    let form = form_of(&parameter.ty)?;
    (!is_mutable).then_some((name, form))
}

/// What holds the elements of a list, as far as the name of its type tells.
fn form_of(ty: &Type) -> Option<Form> {
    let list = |ty: &Type, is_owned| match ty {
        Type::Array(_) => Some(Form::Array { is_owned }),
        Type::Path(TypePath {
            qself: None, path, ..
        }) => {
            let is_vector = path.segments.last()?.ident == "Vec";
            is_vector.then_some(Form::Vector { is_owned })
        }
        Type::Slice(_) if !is_owned => Some(Form::Slice),
        _ => None,
    };
    match without_group(ty) {
        Type::Reference(TypeReference {
            mutability: None,
            elem,
            ..
        }) => list(without_group(elem), false),
        ty => list(ty, true),
    }
}

/// The type within parentheses, and within the invisible ones around a fragment of a macro.
fn without_group(ty: &Type) -> &Type {
    match ty {
        Type::Group(group) => without_group(&group.elem),
        Type::Paren(parentheses) => without_group(&parentheses.elem),
        _ => ty,
    }
}

/// Whether a type is certainly a shared reference to a slice. Nothing else can be written like that.
pub fn is_slice(ty: &Type) -> bool {
    form_of(ty) == Some(Form::Slice)
}

/// Explains why a contract cannot depend on the length of something.
fn check_parameter(name: &Ident, signature: &Signature) -> syn::Result<()> {
    let parameters = signature.inputs.iter().filter_map(|input| match input {
        FnArg::Typed(parameter) => {
            name_of(parameter).map(|(name, is_mutable)| (parameter, name, is_mutable))
        }
        FnArg::Receiver(_) => None,
    });
    let parameters: Vec<_> = parameters
        .filter(|(_, other, _)| is_same(other, name))
        .collect();
    let message = match &*parameters {
        [] => format!(
            "`{name}` is not a parameter of this function; a contract can only depend on the length of a \
             parameter such as `{name}: &[T]`"
        ),
        [(parameter, ..)] if form_of(&parameter.ty).is_none() => format!(
            "the length of `{name}` is not certain; a contract can only depend on the length of a \
             parameter such as `{name}: &[T]`"
        ),
        [(_, _, true)] => format!(
            "`{name}` could become another slice; a contract can only depend on the length of a parameter \
             without `mut`"
        ),
        [_] => return Ok(()),
        _ => format!("more than one parameter looks like `{name}`; give them different names"),
    };
    Err(Error::new(name.span(), message))
}

/// Names all lifetimes that types leave out.
///
/// Functions and closures in these types have lifetimes of their own. An elided lifetime in a path such as
/// `Context` is invisible here, and the compiler asks for `Context<'_>`.
#[derive(Default)]
struct NameLifetimes {
    /// The new names.
    lifetimes: Vec<Lifetime>,
    /// The name for all of them, instead of new ones.
    only: Option<Lifetime>,
    /// Whether some lifetimes already have names.
    has_others: bool,
    error: Option<Error>,
}

impl NameLifetimes {
    fn name(&mut self, span: Span) -> Lifetime {
        if let Some(lifetime) = &self.only {
            return lifetime.clone();
        }
        let name = format!("'__efekt_{}", self.lifetimes.len());
        let lifetime = Lifetime::new(&name, span.resolved_at(Span::call_site()));
        self.lifetimes.push(lifetime.clone());
        lifetime
    }
}

impl VisitMut for NameLifetimes {
    fn visit_lifetime_mut(&mut self, lifetime: &mut Lifetime) {
        if lifetime.ident == "_" {
            *lifetime = self.name(lifetime.span());
        } else {
            self.has_others = true;
        }
    }

    fn visit_type_reference_mut(&mut self, reference: &mut TypeReference) {
        match &mut reference.lifetime {
            Some(lifetime) => self.visit_lifetime_mut(lifetime),
            lifetime @ None => *lifetime = Some(self.name(reference.and_token.span)),
        }
        self.visit_type_mut(&mut reference.elem);
    }

    fn visit_type_impl_trait_mut(&mut self, ty: &mut TypeImplTrait) {
        if self.only.is_some() {
            return visit_mut::visit_type_impl_trait_mut(self, ty);
        }
        let message = "a function whose contract depends on its arguments has to name the types of all \
                       parameters; use a type parameter instead of `impl Trait`";
        self.error
            .get_or_insert_with(|| Error::new_spanned(ty, message));
    }

    fn visit_type_fn_ptr_mut(&mut self, _: &mut TypeFnPtr) {}

    fn visit_parenthesized_generic_arguments_mut(&mut self, _: &mut ParenthesizedGenericArguments) {
    }
}

/// Calls a function of `efekt` that tells the slot of a call what it means for the arguments.
///
/// `lengths` have the lengths of the arguments as their types, as far as they are known.
/// `callee` is the variable that contains the function.
pub fn call(
    call: Expr,
    lengths: Vec<Option<Expr>>,
    callee: &Ident,
    slot: &Ident,
    span: Span,
) -> Expr {
    let pair = |elems| {
        Expr::Tuple(ExprTuple {
            attrs: Vec::new(),
            paren_token: Paren(span),
            elems,
        })
    };
    let types = lengths.iter().map(|_| quote!(_));
    let generics = quote_spanned!(span=> _, (#(#types,)*), _, _, _, _);
    let lengths = lengths
        .into_iter()
        .rfold(pair(Punctuated::new()), |rest, length| {
            let length = length.unwrap_or_else(|| named(private("Unmeasured", None, span)));
            pair(Punctuated::from_iter([length, rest]))
        });
    let arguments = [call, named(callee.clone()), lengths, named(slot.clone())];
    generated_call("called", Some(generics), arguments, span)
}

#[cfg(test)]
mod tests {
    use syn::parse_quote;

    use super::*;
    use crate::environment::compact;

    /// The signature after lifetimes have names, and the contract that callers see.
    fn exported(mut signature: Signature, contract: &TokenStream) -> syn::Result<[String; 2]> {
        let mut attributes = vec![parse_quote!(#[effects(#contract)])];
        let grade = Grade::take_contract(&mut attributes)?.expect("a contract");
        let symbols = Symbols::of(&mut signature, &grade)?.expect("lengths");
        let contract = compact(symbols.exported(&grade)).replace("::efekt::grade::", "");
        Ok([compact(signature.into_token_stream()), contract])
    }

    #[test]
    fn callers_see_the_positions_of_slices() {
        let signature = parse_quote!(async fn copy<T>(from: &[T], (a, b): (u8, u8), to: &'a [u8]));
        let contract = quote!(Read = exactly(2 * to.len()), Write = at_most(1));
        let [signature, contract] = exported(signature, &contract).expect("valid");
        assert_eq!(
            signature,
            "asyncfncopy<'__efekt_0,T>(from:&'__efekt_0[T],(a,b):(u8,u8),to:&'a[u8])",
        );
        assert_eq!(
            contract,
            "Depends<(&'__efekt_0[T],(u8,u8),&'a[u8],),(Occurs<Read,Exactly<Linear<Times<0>,\
             Each<Argument<0usize>,Times<0>,Each<Argument<1usize>,Times<0>,\
             Each<Argument<2usize>,Times<2>>>>>>>,(Occurs<Write,AtMost<Times<1>>>,()))>",
        );
    }

    #[test]
    fn all_lifetimes_of_parameters_have_names() {
        for (signature, expected) in [
            (
                parse_quote!(async fn first(items: &[u8]) -> Result<Option<&u8>, Cow<'_, str>>),
                "asyncfnfirst<'__efekt_0>(items:&'__efekt_0[u8])\
                 ->Result<Option<&'__efekt_0u8>,Cow<'__efekt_0,str>>",
            ),
            (
                parse_quote!(async fn first(items: &[u8], f: fn(&u8) -> &u8, g: &dyn Fn(&u8))),
                "asyncfnfirst<'__efekt_0,'__efekt_1>(items:&'__efekt_0[u8],f:fn(&u8)->&u8,\
                 g:&'__efekt_1dynFn(&u8))",
            ),
            (
                parse_quote!(async fn first<'a>(items: &[u8], s: &'a str) -> Result<&u8, ()>),
                "asyncfnfirst<'__efekt_0,'a>(items:&'__efekt_0[u8],s:&'astr)->Result<&u8,()>",
            ),
        ] {
            let [signature, _] =
                exported(signature, &quote!(Read = exactly(items.len()))).expect("valid");
            assert_eq!(signature, expected);
        }
    }

    #[test]
    fn unsuitable_parameters_are_explained() {
        for (signature, expected) in [
            (
                parse_quote!(async fn f(others: &[u8])),
                "`items` is not a parameter of this function; a contract can only depend on the length of a \
                 parameter such as `items: &[T]`",
            ),
            (
                parse_quote!(async fn f(items: &mut [u8])),
                "the length of `items` is not certain; a contract can only depend on the length of a \
                 parameter such as `items: &[T]`",
            ),
            (
                parse_quote!(async fn f(mut items: &[u8])),
                "`items` could become another slice; a contract can only depend on the length of a parameter \
                 without `mut`",
            ),
            (
                parse_quote!(async fn f(items: &[u8], r#items: &[u8])),
                "more than one parameter looks like `items`; give them different names",
            ),
        ] {
            let error = exported(signature, &quote!(Read = exactly(items.len())));
            assert_eq!(error.expect_err("invalid").to_string(), expected);
        }
    }
}
