//! Generates what a graded function sees instead of a service.
//!
//! The methods have the signatures of the service, but return operations that carry the declared
//! effects. This is how a grade reaches the function that awaits the operation: the compiler resolves
//! the method call, and with it the type.

use proc_macro2::{Span, TokenStream};
use quote::{ToTokens, quote};
use syn::ext::IdentExt;
use syn::spanned::Spanned;
use syn::visit_mut::{self, VisitMut};
use syn::{
    Attribute, Error, FnArg, GenericParam, Generics, Ident, ItemTrait, Pat, PatIdent, PatType,
    Path, ReceiverKind, ReturnType, Safety, Signature, Token, TraitItem, TraitItemFn, Type,
    TypeImplTrait, TypeParamBound, parse_quote, parse_quote_spanned,
};

use crate::grade::Grade;
use crate::names::{self, Names};
use crate::{capture, environment, number};

/// The code that lets a graded function use a service.
pub struct Operations {
    /// The items next to the service.
    pub items: TokenStream,
    /// The method of the accessor trait that wraps an environment.
    pub method: TokenStream,
}

impl Operations {
    /// Removes every `#[emits(...)]` from a service, and generates the corresponding operations.
    pub fn take(service: &mut ItemTrait, names: &Names) -> syn::Result<Self> {
        let mut methods = Vec::new();
        for item in &mut service.items {
            if let TraitItem::Fn(method) = item {
                let grade = Grade::take_emissions(&mut method.attrs)?;
                methods.push((method.clone(), grade));
            }
        }
        let has_grades = methods.iter().any(|(_, grade)| grade.is_some());
        let Names {
            key,
            accessor_trait,
            accessor,
            environment,
            operations,
        } = names;
        let vis = &service.vis;
        let cfg: Vec<_> = service
            .attrs
            .iter()
            .filter(|attribute| capture::is_named(attribute, "cfg"))
            .collect();

        let env = names::variable("env", Span::call_site());
        let rest = names::variable("rest", Span::call_site());
        let mut items = wrapper(service, names, &cfg);
        let (ty, value) = if has_grades {
            let methods = methods
                .iter()
                .map(|(method, grade)| operation(service, method, grade.as_ref()))
                .collect::<syn::Result<TokenStream>>()?;
            let name = &service.ident;
            let mut generics = service.generics.clone();
            NameSelf.visit_generics_mut(&mut generics);
            let where_clause = &generics.where_clause;
            items.extend(quote! {
                #(#cfg)*
                #[doc(hidden)]
                #vis struct #operations<'__env, __S> {
                    __efekt_service: &'__env __S,
                }

                #(#cfg)*
                impl<__S> ::core::clone::Clone for #operations<'_, __S> {
                    fn clone(&self) -> Self {
                        *self
                    }
                }

                #(#cfg)*
                impl<__S> ::core::marker::Copy for #operations<'_, __S> {}

                #(#cfg)*
                #[allow(dead_code, deprecated, clippy::all, clippy::pedantic)]
                impl<'__env, __S: #name> #operations<'__env, __S> #where_clause {
                    #methods
                }
            });
            (
                quote!(#operations<'__env, <Self as #accessor_trait>::#name>),
                quote!(#operations { __efekt_service: <Self as #accessor_trait>::#accessor(#env) }),
            )
        } else {
            let ty = quote!(::efekt::ServiceWithoutEmits<#key>);
            (ty.clone(), quote!(<#ty>::__new()))
        };
        let method = quote! {
            #[doc(hidden)]
            #[allow(unused_variables)]
            fn __efekt_track<'__env, __Rest>(
                #env: &'__env Self,
                #rest: __Rest,
            ) -> #environment<#ty, __Rest> {
                #environment { __efekt_operations: #value, __efekt_rest: #rest }
            }
        };
        Ok(Self { items, method })
    }
}

/// Generates the wrapper that provides the operations of a service in an environment.
///
/// The accessor is inherent, so that calling it needs no import, and other accessors are found by
/// dereferencing. This is why the names of accessors have to be compared: Rust stops at the first one.
fn wrapper(service: &ItemTrait, names: &Names, cfg: &[&Attribute]) -> TokenStream {
    let Names {
        key,
        accessor,
        environment,
        ..
    } = names;
    let vis = &service.vis;
    let characters = characters(accessor);
    quote! {
        #(#cfg)*
        #[doc(hidden)]
        #[derive(::core::clone::Clone, ::core::marker::Copy)]
        #vis struct #environment<__Operations, __Rest> {
            __efekt_operations: __Operations,
            __efekt_rest: __Rest,
        }

        #(#cfg)*
        #[allow(dead_code)]
        impl<__Operations, __Rest> #environment<__Operations, __Rest> {
            #vis fn #accessor(&self) -> &__Operations
            where
                __Rest: ::efekt::__private::Without<#key>,
            {
                &self.__efekt_operations
            }
        }

        #(#cfg)*
        impl ::efekt::__private::Named for #key {
            type Name = #characters;
        }

        #(#cfg)*
        impl<__Operations, __Rest, __Key> ::efekt::__private::Without<__Key>
            for #environment<__Operations, __Rest>
        where
            #key: ::efekt::__private::DiffersFrom<__Key>,
            __Rest: ::efekt::__private::Without<__Key>,
        {
        }

        #(#cfg)*
        impl<__Operations, __Rest> ::core::ops::Deref for #environment<__Operations, __Rest> {
            type Target = __Rest;

            fn deref(&self) -> &__Rest {
                &self.__efekt_rest
            }
        }
    }
}

/// Turns a name into a list of numbers, which the compiler can compare.
fn characters(name: &Ident) -> TokenStream {
    let name = name.unraw().to_string();
    name.chars().rev().fold(quote!(()), |rest, character| {
        let number = number::digits(u32::from(character).into(), Span::call_site());
        quote!((#number, #rest))
    })
}

/// Generates the method that creates an operation, if a graded function could call it.
fn operation(
    service: &ItemTrait,
    method: &TraitItemFn,
    grade: Option<&Grade>,
) -> syn::Result<TokenStream> {
    let TraitItemFn { attrs, sig, .. } = method;
    let unsupported = |tokens: &dyn ToTokens, message| match grade {
        Some(_) => Err(Error::new_spanned(tokens, message)),
        None => Ok(TokenStream::new()),
    };
    if let Safety::Unsafe(unsafety) = &sig.safety {
        return unsupported(unsafety, "`#[emits]` does not support unsafe methods");
    }
    let Some(receiver) = shared_receiver(sig) else {
        return unsupported(&sig.ident, "`#[emits]` needs a method that takes `&self`");
    };

    let returned = match &sig.output {
        ReturnType::Default => parse_quote!(()),
        ReturnType::Type(_, ty) => (**ty).clone(),
    };
    let has_effects = grade.is_some_and(|grade| !grade.is_empty());
    let is_operation = has_effects || sig.asyncness.is_some() || is_impl_future(&returned);
    if has_effects && sig.asyncness.is_none() && matches!(sig.output, ReturnType::Default) {
        let message = "a method with effects must be an `async fn` or return a future, because an \
                       effect counts when it is awaited";
        return Err(Error::new_spanned(&sig.ident, message));
    }
    let grade_type = grade.map_or_else(
        || quote!(::efekt::grade::Ungraded),
        ToTokens::to_token_stream,
    );
    let output: Type = if sig.asyncness.is_some() {
        parse_quote! {
            ::efekt::Operation<impl ::core::future::Future<Output = #returned>, #grade_type>
        }
    } else if is_operation {
        let span = Span::call_site().located_at(returned.span());
        parse_quote_spanned!(span=> ::efekt::Operation<#returned, #grade_type>)
    } else {
        returned
    };

    let mut signature = Signature {
        asyncness: None,
        output: parse_quote!(-> #output),
        ..sig.clone()
    };
    let mut arguments = Vec::new();
    for (index, input) in signature.inputs.iter_mut().enumerate() {
        match input {
            FnArg::Receiver(_) => *input = receiver.clone(),
            FnArg::Typed(PatType { attrs, pat, .. }) => {
                attrs.retain(capture::is_condition);
                let name = argument(index, pat);
                **pat = parse_quote!(#name);
                arguments.push(quote!(#(#attrs)* #name));
            }
        }
    }
    if grade.is_none() && !is_operation {
        let bounds = &mut signature.generics.make_where_clause().predicates;
        bounds.push(parse_quote!(::efekt::__private::Method<__S>: ::efekt::__private::Annotated));
    }
    NameSelf.visit_signature_mut(&mut signature);
    CaptureAll.visit_return_type_mut(&mut signature.output);

    let name = &service.ident;
    let method = &sig.ident;
    let turbofish = turbofish(&sig.generics);
    let mut body =
        quote!(<__S as #name>::#method #turbofish (self.__efekt_service, #(#arguments),*));
    if is_operation {
        body = quote!(::efekt::Operation::__new(#body));
    }
    let attributes = attrs.iter().filter(|attribute| is_kept(attribute));
    let vis = &service.vis;
    Ok(quote! {
        #(#attributes)*
        #vis #signature {
            #body
        }
    })
}

/// Returns `&self` if the method can be called through a shared reference.
fn shared_receiver(signature: &Signature) -> Option<FnArg> {
    let receiver = signature.receiver()?;
    match &receiver.kind {
        ReceiverKind::Reference(_, lifetime, None) => Some(parse_quote!(&#lifetime self)),
        ReceiverKind::Typed(_, ty) => match &**ty {
            Type::Reference(reference)
                if reference.mutability.is_none()
                    && environment::compact(&reference.elem) == "Self" =>
            {
                let lifetime = &reference.lifetime;
                Some(parse_quote!(&#lifetime self))
            }
            _ => None,
        },
        _ => None,
    }
}

fn argument(index: usize, pattern: &Pat) -> Ident {
    match pattern {
        Pat::Ident(PatIdent { ident, .. }) => ident.clone(),
        _ => names::variable(&format!("argument{index}"), Span::call_site()),
    }
}

/// Returns whether a type is `impl Future` or `impl IntoFuture`.
fn is_impl_future(ty: &Type) -> bool {
    let is_future = |path: &Path| {
        let last = path.segments.last();
        last.is_some_and(|last| last.ident == "Future" || last.ident == "IntoFuture")
    };
    let Type::ImplTrait(ty) = ty else {
        return false;
    };
    ty.bounds
        .iter()
        .any(|bound| matches!(bound, TypeParamBound::Trait(bound) if is_future(&bound.path)))
}

fn turbofish(generics: &Generics) -> Option<TokenStream> {
    let arguments: Vec<_> = generics
        .params
        .iter()
        .filter_map(|parameter| match parameter {
            GenericParam::Type(parameter) => Some(&parameter.ident),
            GenericParam::Const(parameter) => Some(&parameter.ident),
            GenericParam::Lifetime(_) => None,
        })
        .collect();
    (!arguments.is_empty()).then(|| quote!(::<#(#arguments),*>))
}

fn is_kept(attribute: &Attribute) -> bool {
    let kept = ["deprecated", "doc", "must_use"];
    capture::is_condition(attribute) || kept.iter().any(|name| attribute.path().is_ident(name))
}

/// Replaces `Self`, which is the service in its declaration, by the type parameter for it.
struct NameSelf;

impl VisitMut for NameSelf {
    fn visit_path_mut(&mut self, path: &mut Path) {
        if path.leading_colon.is_none()
            && let Some(first) = path.segments.first_mut()
            && first.ident == "Self"
        {
            first.ident = Ident::new("__S", first.ident.span());
        }
        visit_mut::visit_path_mut(self, path);
    }
}

/// Lets returned `impl Trait` types capture every lifetime, as they do in a trait in any edition.
struct CaptureAll;

impl VisitMut for CaptureAll {
    fn visit_type_impl_trait_mut(&mut self, ty: &mut TypeImplTrait) {
        ty.impl_token = Token![impl](Span::call_site().located_at(ty.impl_token.span));
        visit_mut::visit_type_impl_trait_mut(self, ty);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::environment::compact;

    fn expand(mut service: ItemTrait) -> syn::Result<(ItemTrait, String)> {
        let names = Names::new(&service.ident, None)?;
        let Operations { items, method } = Operations::take(&mut service, &names)?;
        let code = compact(items) + &compact(method);
        Ok((service, code.replace("::efekt::", "")))
    }

    fn message(service: ItemTrait) -> String {
        expand(service).err().expect("invalid").to_string()
    }

    #[test]
    fn a_method_returns_an_operation_with_the_declared_grade() {
        let (service, code) = expand(parse_quote! {
            pub trait Database {
                #[emits(Read)]
                async fn find(&self, id: u64) -> Option<Self::User>;
                #[emits(Write = 2)]
                fn save<'a>(&'a self, user: &'a str) -> impl Future<Output = ()> + Send;
                async fn unknown(&self);
                fn count(&self) -> usize;
                #[emits()]
                fn name(&self) -> &str;
            }
        })
        .unwrap();
        assert!(!compact(service).contains("emits"));
        for expected in [
            "pubfnfind(&self,id:u64)->Operation<impl::core::future::Future<Output=Option<__S::User>\
             >,(grade::Occurs<Read,grade::Exactly<grade::Times<1>>>,())>{\
             Operation::__new(<__SasDatabase>::find(self.__efekt_service,id))}",
            "pubfnsave<'a>(&'aself,user:&'astr)->Operation<implFuture<Output=()>+Send,\
             (grade::Occurs<Write,grade::Exactly<grade::Times<2>>>,())>{",
            "pubfnunknown(&self)->Operation<impl::core::future::Future<Output=()>,\
             grade::Ungraded>{",
            "pubfncount(&self)->usizewhere__private::Method<__S>:__private::Annotated{\
             <__SasDatabase>::count(self.__efekt_service,)}",
            "pubfnname(&self)->&str{<__SasDatabase>::name(self.__efekt_service,)}",
        ] {
            assert!(code.contains(expected), "{expected}\n{code}");
        }
    }

    #[test]
    fn a_service_without_emits_has_no_operations() {
        let (_, code) = expand(parse_quote!(
            trait Clock {
                async fn now(&self);
            }
        ))
        .unwrap();
        assert!(code.contains("ServiceWithoutEmits<ClockKey>"), "{code}");
        assert!(!code.contains("fnnow"), "{code}");
    }

    #[test]
    fn a_method_with_effects_must_be_awaited_through_a_shared_reference() {
        let message = |method: TraitItemFn| message(parse_quote!(trait Database { #method }));
        assert_eq!(
            message(parse_quote!(
                #[emits(Read)]
                fn find(&self) {}
            )),
            "a method with effects must be an `async fn` or return a future, because an effect \
             counts when it is awaited",
        );
        let expected = "`#[emits]` needs a method that takes `&self`";
        assert_eq!(
            message(parse_quote!(
                #[emits(Read)]
                async fn find(self) {}
            )),
            expected
        );
        assert_eq!(
            message(parse_quote!(
                #[emits(Read)]
                async fn find(&mut self) {}
            )),
            expected
        );
        assert_eq!(
            message(parse_quote!(
                #[emits(Read)]
                async fn find() {}
            )),
            expected
        );
        assert_eq!(
            message(parse_quote!(
                #[emits(Read)]
                async unsafe fn find(&self) {}
            )),
            "`#[emits]` does not support unsafe methods",
        );
    }
}
