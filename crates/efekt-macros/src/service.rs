use std::mem;

use proc_macro2::{Span, TokenStream};
use quote::{ToTokens, quote};
use syn::parse::Parser;
use syn::{
    Error, FnArg, GenericArgument, Ident, Item, ItemTrait, LitStr, PathArguments, Receiver,
    ReceiverKind, ReturnType, Signature, TraitItem, TraitItemFn, Type, TypePath, parse_quote,
    parse_quote_spanned,
};

use crate::names::Names;
use crate::operations::Operations;
use crate::{capture, grade};

pub fn expand(options: TokenStream, mut item: TokenStream) -> TokenStream {
    let expansion = match syn::parse2(item.clone()) {
        Ok(Item::Trait(service)) => {
            let expansion = expand_trait(options, service.clone());
            if expansion.is_err() {
                item = without_emissions(service).into_token_stream();
            }
            expansion
        }
        Ok(_) => Err(Error::new(
            Span::call_site(),
            "#[service] can only be applied to a trait",
        )),
        Err(error) => Err(error),
    };
    expansion.unwrap_or_else(|error| {
        let error = error.into_compile_error();
        quote!(#item #error)
    })
}

/// Removes the attributes that only an expansion without errors processes.
fn without_emissions(mut service: ItemTrait) -> ItemTrait {
    for method in methods(&mut service) {
        method
            .attrs
            .retain(|attribute| !grade::contains(&attribute.meta, "emits"));
    }
    service
}

#[derive(Debug, Default)]
struct Options {
    send: bool,
    accessor: Option<Ident>,
}

impl Options {
    fn parse(tokens: TokenStream) -> syn::Result<Self> {
        let mut options = Self::default();
        let parser = syn::meta::parser(|option| {
            if option.path.is_ident("send") {
                if mem::replace(&mut options.send, true) {
                    return Err(option.error("`send` is set more than once"));
                }
            } else if option.path.is_ident("accessor") {
                let name: LitStr = option.value()?.parse()?;
                let accessor = name.parse().map_err(|_| {
                    let message = format!("`{}` is not a valid accessor name", name.value());
                    Error::new(name.span(), message)
                })?;
                if options.accessor.replace(accessor).is_some() {
                    return Err(option.error("`accessor` is set more than once"));
                }
            } else {
                return Err(option
                    .error("unsupported service option; expected `send` or `accessor = \"...\"`"));
            }
            Ok(())
        });
        parser.parse2(tokens)?;
        Ok(options)
    }
}

fn expand_trait(options: TokenStream, mut service: ItemTrait) -> syn::Result<TokenStream> {
    let options = Options::parse(options).and_then(|options| {
        let names = Names::new(&service.ident, options.accessor)?;
        Ok((options.send, names))
    });
    let (send, names) = match (options, reject_generics(&service)) {
        (Ok(options), Ok(())) => options,
        (Err(mut error), Err(other)) => {
            error.combine(other);
            return Err(error);
        }
        (Err(error), _) | (_, Err(error)) => return Err(error),
    };
    let Names {
        key,
        accessor_trait,
        accessor,
        ..
    } = &names;
    let Operations { items, method } = Operations::take(&mut service, &names)?;

    service.colon_token.get_or_insert_default();
    service
        .supertraits
        .push(parse_quote!(::efekt::Service<#key, ServiceKey = #key>));
    if send {
        service.supertraits.push(parse_quote!(::core::marker::Sync));
        for method in methods(&mut service) {
            promise_send(method);
        }
    } else if methods(&mut service).any(|method| method.sig.asyncness.is_some()) {
        service
            .attrs
            .insert(0, parse_quote!(#[allow(async_fn_in_trait)]));
    }

    let name = &service.ident;
    let vis = &service.vis;
    let cfg: Vec<_> = service
        .attrs
        .iter()
        .filter(|attribute| capture::is_named(attribute, "cfg"))
        .collect();
    let key_doc = format!("Identifies the [`{name}`] service.");
    let accessor_trait_doc = format!("An environment that provides the [`{name}`] service.");
    let accessor_doc = format!("Borrows the [`{name}`] service.");
    let hint = format!(
        "an environment provides `{name}` through a `#[provides({name})]` field whose type \
         implements `{name}`"
    );
    let effect_hint = format!(
        "a function with `#[effect]` that uses `{name}`, directly or through another effect, \
         needs `#[requires({name})]`"
    );

    Ok(quote! {
        #service

        #(#cfg)*
        #[doc = #key_doc]
        #[allow(clippy::empty_enums)]
        #vis enum #key {}

        #(#cfg)*
        #[doc = #accessor_trait_doc]
        #[diagnostic::on_unimplemented(note = #hint, note = #effect_hint)]
        #vis trait #accessor_trait:
            ::efekt::Provides<#key, Provided = <Self as #accessor_trait>::#name>
        {
            /// The implementation that the environment provides.
            type #name: #name;

            #[doc = #accessor_doc]
            fn #accessor(&self) -> &<Self as #accessor_trait>::#name;

            #method
        }

        #(#cfg)*
        #[diagnostic::do_not_recommend]
        impl<__Env> #accessor_trait for __Env
        where
            __Env: ::efekt::Provides<#key> + ?::core::marker::Sized,
            __Env::Provided: #name,
        {
            type #name = __Env::Provided;

            fn #accessor(&self) -> &__Env::Provided {
                <__Env as ::efekt::Provides<#key>>::provided(self)
            }
        }

        #items
    })
}

fn reject_generics(service: &ItemTrait) -> syn::Result<()> {
    let parameters = &service.generics.params;
    if parameters.is_empty() {
        Ok(())
    } else {
        Err(Error::new_spanned(
            parameters,
            "#[service] does not support generic traits; use associated types instead",
        ))
    }
}

fn methods(service: &mut ItemTrait) -> impl Iterator<Item = &mut TraitItemFn> {
    service.items.iter_mut().filter_map(|item| match item {
        TraitItem::Fn(method) => Some(method),
        _ => None,
    })
}

/// Rewrites an `async fn` as a function that returns a `Send` future.
fn promise_send(method: &mut TraitItemFn) {
    let Some(asyncness) = method.sig.asyncness.take() else {
        return;
    };
    let output = match &method.sig.output {
        ReturnType::Default => parse_quote!(()),
        ReturnType::Type(_, output) => output.clone(),
    };
    let send = Ident::new("Send", signature_end(&method.sig));
    method.sig.output = parse_quote_spanned! {asyncness.span=>
        -> impl ::core::future::Future<Output = #output> + ::core::marker::#send
    };
    if let Some(body) = &mut method.default {
        let receiver = method
            .sig
            .receiver()
            .filter(|receiver| owns_service(receiver));
        if let Some(span) = receiver.map(|receiver| receiver.self_token.span) {
            let bounds = &mut method.sig.generics.make_where_clause().predicates;
            bounds.push(parse_quote_spanned!(span=> Self: ::core::marker::Send));
        }
        let parameters = method.sig.inputs.iter_mut().enumerate();
        let moves = parameters.filter_map(|(index, parameter)| match parameter {
            FnArg::Typed(parameter) => Some(capture::parameter(index, parameter)),
            FnArg::Receiver(receiver) => is_owned(receiver).then(|| capture_receiver(receiver)),
        });
        let isolated = capture::isolate(body, &output);
        *body = parse_quote!({
            async move {
                #(#moves)*
                #isolated
            }
        });
    }
}

/// Returns the span of the last token before the `where` clause.
///
/// The compiler suggests to add a missing `where` clause after the return type, so the return type
/// that the macro generates has to end here.
fn signature_end(signature: &Signature) -> Span {
    let output = signature.output.to_token_stream().into_iter().last();
    output.map_or_else(|| signature.paren_token.span.close(), |token| token.span())
}

/// Returns whether dropping the receiver can have an effect, unlike dropping a reference.
fn is_owned(receiver: &Receiver) -> bool {
    match &receiver.kind {
        ReceiverKind::Value => true,
        ReceiverKind::Typed(_, ty) => !is_borrowed(ty),
        _ => false,
    }
}

/// Returns whether a future that owns the receiver is `Send` only if the service is.
///
/// Behind a shared reference, as in `Arc<&Self>`, it is enough that the service is `Sync`.
///
/// A future that uses a mutable reference to the service has the same requirement. It is not
/// included, because the future captures a reference only if the body uses it. Adding a bound to the
/// other methods would exclude services that work without it, so the declaration has to state it.
fn owns_service(receiver: &Receiver) -> bool {
    is_owned(receiver)
        && !matches!(&receiver.kind, ReceiverKind::Typed(_, ty) if has_shared_reference(ty))
}

/// Returns whether the type of a receiver is a reference or a pinned reference.
fn is_borrowed(ty: &Type) -> bool {
    let is_pin = |path: &TypePath| {
        let last = path.path.segments.last();
        last.is_some_and(|segment| segment.ident == "Pin")
    };
    match ty {
        Type::Reference(_) => true,
        Type::Path(path) if !is_pin(path) => false,
        _ => target(ty).is_some_and(is_borrowed),
    }
}

/// Returns whether the type of a receiver reaches the service through a shared reference.
fn has_shared_reference(ty: &Type) -> bool {
    matches!(ty, Type::Reference(reference) if reference.mutability.is_none())
        || target(ty).is_some_and(has_shared_reference)
}

/// Returns the type that the type of a receiver points to, such as `Self` for `Arc<Self>`.
fn target(ty: &Type) -> Option<&Type> {
    match ty {
        Type::Reference(reference) => Some(&reference.elem),
        Type::Group(group) => Some(&group.elem),
        Type::Paren(paren) => Some(&paren.elem),
        Type::Path(path) => match &path.path.segments.last()?.arguments {
            PathArguments::AngleBracketed(arguments) => {
                arguments.args.iter().find_map(|argument| match argument {
                    GenericArgument::Type(ty) => Some(ty),
                    _ => None,
                })
            }
            _ => None,
        },
        _ => None,
    }
}

/// Moves the whole receiver into the future, even if the body does not use it.
///
/// `self` cannot be bound again like a parameter. Borrowing it makes the `async move` block capture
/// it, whereas `let _ = self` would not.
fn capture_receiver(receiver: &Receiver) -> TokenStream {
    let conditions = receiver
        .attrs
        .iter()
        .filter(|attribute| capture::is_condition(attribute));
    let conditions = conditions.map(capture::allow_expected);
    let receiver = &receiver.self_token;
    quote!(#(#conditions)* let _ = &#receiver;)
}

#[cfg(test)]
mod tests {
    use syn::File;

    use super::*;
    use crate::environment::compact;

    fn items(options: TokenStream, item: &TokenStream) -> Vec<Item> {
        syn::parse2::<File>(expand(options, item.clone()))
            .unwrap()
            .items
    }

    fn declaration(options: TokenStream, item: &TokenStream) -> String {
        compact(&items(options, item)[0])
    }

    fn options_error(options: TokenStream) -> String {
        Options::parse(options).unwrap_err().to_string()
    }

    #[test]
    fn options_are_parsed_in_any_order() {
        assert!(!Options::parse(quote!()).unwrap().send);
        for options in [
            quote!(send, accessor = "db"),
            quote!(accessor = "db", send,),
        ] {
            let options = Options::parse(options).unwrap();
            assert!(options.send);
            assert_eq!(options.accessor.unwrap(), "db");
        }
    }

    #[test]
    fn invalid_options_are_explained() {
        let unsupported = "unsupported service option; expected `send` or `accessor = \"...\"`";

        assert_eq!(options_error(quote!(unknown)), unsupported);
        assert_eq!(options_error(quote!(Send)), unsupported);
        assert_eq!(options_error(quote!(send = true)), "expected `,`");
        assert_eq!(
            options_error(quote!(accessor = "a", accessor = "b")),
            "`accessor` is set more than once",
        );
        for name in ["", "1db", "my db", "self", "db()"] {
            assert_eq!(
                options_error(quote!(accessor = #name)),
                format!("`{name}` is not a valid accessor name"),
            );
        }
    }

    #[test]
    fn a_local_service_keeps_its_declaration() {
        let actual = declaration(
            quote!(),
            &quote! {
                /// Stores users.
                #[must_use]
                pub(crate) unsafe trait Database: Debug
                where
                    Self: Sized,
                {
                    type Row;
                    const LIMIT: usize = 10;
                    #[inline]
                    async fn find<T: Id>(&self, mut id: T) -> Option<&Self::Row> {
                        id.next().await
                    }
                    fn count(&self) -> usize;
                }
            },
        );
        let expected = quote! {
            #[allow(async_fn_in_trait)]
            /// Stores users.
            #[must_use]
            pub(crate) unsafe trait Database:
                Debug + ::efekt::Service<DatabaseKey, ServiceKey = DatabaseKey>
            where
                Self: Sized,
            {
                type Row;
                const LIMIT: usize = 10;
                #[inline]
                async fn find<T: Id>(&self, mut id: T) -> Option<&Self::Row> {
                    id.next().await
                }
                fn count(&self) -> usize;
            }
        };

        assert_eq!(actual, compact(expected));
    }

    #[test]
    fn a_send_service_changes_only_async_methods() {
        let actual = declaration(
            quote!(send),
            &quote! {
                trait Database {
                    /// Finds a user.
                    #[must_use]
                    async fn find<'a, T>(&self, id: &'a T) -> Option<&'a str>
                    where
                        T: Id;
                    async fn clear(&self);
                    fn count(&self, (a, b): Range) -> usize { a + b }
                    fn watch(&self) -> impl Future<Output = ()>;
                }
            },
        );
        let expected = quote! {
            trait Database:
                ::efekt::Service<DatabaseKey, ServiceKey = DatabaseKey> + ::core::marker::Sync
            {
                /// Finds a user.
                #[must_use]
                fn find<'a, T>(&self, id: &'a T)
                    -> impl ::core::future::Future<Output = Option<&'a str>> + ::core::marker::Send
                where
                    T: Id;
                fn clear(&self)
                    -> impl ::core::future::Future<Output = ()> + ::core::marker::Send;
                fn count(&self, (a, b): Range) -> usize { a + b }
                fn watch(&self) -> impl Future<Output = ()>;
            }
        };

        assert_eq!(actual, compact(expected));
    }

    #[test]
    fn a_send_service_states_the_type_of_returned_values() {
        let actual = declaration(
            quote!(send),
            &quote! {
                trait Database {
                    async fn find(&self) -> Option<Box<dyn Id>> {
                        if self.empty() {
                            return None;
                        }
                        let ids = || return 1;
                        let ids = async { return 1 };
                        fn id() { return 1; }
                        Some(Box::new(1))
                    }
                }
            },
        );
        let expected = quote! {
            trait Database: ::efekt::Service<DatabaseKey, ServiceKey = DatabaseKey>
                + ::core::marker::Sync
            {
                fn find(&self) -> impl ::core::future::Future<Output = Option<Box<dyn Id>>>
                    + ::core::marker::Send
                {
                    async move {
                        let __efekt_result: Option<Box<dyn Id>> = match () {
                            () => {
                                if self.empty() {
                                    return ::core::convert::identity::<Option<Box<dyn Id>>>(None);
                                }
                                let ids = || return 1;
                                let ids = async { return 1 };
                                fn id() { return 1; }
                                Some(Box::new(1))
                            }
                        };
                        #[allow(unreachable_code)]
                        return __efekt_result;
                    }
                }
            }
        };

        assert_eq!(actual, compact(expected));
    }

    #[test]
    fn a_send_service_moves_every_parameter_into_the_default_future() {
        let actual = declaration(
            quote!(send),
            &quote! {
                trait Database {
                    async fn find(&self, mut id: u64, _guard: Guard, (a, b): Range) {
                        id += a;
                    }
                }
            },
        );
        let expected = quote! {
            trait Database:
                ::efekt::Service<DatabaseKey, ServiceKey = DatabaseKey> + ::core::marker::Sync
            {
                fn find(&self, id: u64, __efekt_parameter2: Guard, __efekt_parameter3: Range)
                    -> impl ::core::future::Future<Output = ()> + ::core::marker::Send
                {
                    async move {
                        let mut id = id;
                        let __efekt_parameter2 = __efekt_parameter2;
                        let _guard = __efekt_parameter2;
                        let __efekt_parameter3 = __efekt_parameter3;
                        let (a, b) = __efekt_parameter3;
                        let __efekt_result: () = match () { () => { id += a; } };
                        #[allow(unreachable_code)]
                        return __efekt_result;
                    }
                }
            }
        };

        assert_eq!(actual, compact(expected));
    }

    #[test]
    fn a_send_service_captures_an_owned_receiver() {
        let actual = declaration(
            quote!(send),
            &quote! {
                trait Connection {
                    async fn close(mut self) {}
                    async fn share(self: Arc<Self>) where Self: Sized {}
                    async fn ping(&mut self) {}
                    async fn poll(self: &Self) {}
                    async fn pinned(self: ::core::pin::Pin<&mut Self>) {}
                    async fn open(self);
                }
            },
        );
        let expected = quote! {
            trait Connection:
                ::efekt::Service<ConnectionKey, ServiceKey = ConnectionKey> + ::core::marker::Sync
            {
                fn close(mut self)
                    -> impl ::core::future::Future<Output = ()> + ::core::marker::Send
                where
                    Self: ::core::marker::Send
                {
                    async move { let _ = &self; let __efekt_result: () = match () { () => {} }; #[allow(unreachable_code)] return __efekt_result; }
                }
                fn share(self: Arc<Self>)
                    -> impl ::core::future::Future<Output = ()> + ::core::marker::Send
                where
                    Self: Sized,
                    Self: ::core::marker::Send
                {
                    async move { let _ = &self; let __efekt_result: () = match () { () => {} }; #[allow(unreachable_code)] return __efekt_result; }
                }
                fn ping(&mut self)
                    -> impl ::core::future::Future<Output = ()> + ::core::marker::Send
                {
                    async move { let __efekt_result: () = match () { () => {} }; #[allow(unreachable_code)] return __efekt_result; }
                }
                fn poll(self: &Self)
                    -> impl ::core::future::Future<Output = ()> + ::core::marker::Send
                {
                    async move { let __efekt_result: () = match () { () => {} }; #[allow(unreachable_code)] return __efekt_result; }
                }
                fn pinned(self: ::core::pin::Pin<&mut Self>)
                    -> impl ::core::future::Future<Output = ()> + ::core::marker::Send
                {
                    async move { let __efekt_result: () = match () { () => {} }; #[allow(unreachable_code)] return __efekt_result; }
                }
                fn open(self)
                    -> impl ::core::future::Future<Output = ()> + ::core::marker::Send;
            }
        };

        assert_eq!(actual, compact(expected));
    }

    #[test]
    fn a_receiver_requires_a_send_service_only_if_it_owns_it() {
        let receiver = |tokens| match syn::parse2(tokens).unwrap() {
            FnArg::Receiver(receiver) => (is_owned(&receiver), owns_service(&receiver)),
            FnArg::Typed(_) => panic!("expected a receiver"),
        };

        for owned in [
            quote!(self),
            quote!(mut self),
            quote!(self: Self),
            quote!(self: Arc<Self>),
            quote!(self: ::std::sync::Arc<Self>),
            quote!(self: Pin<Arc<Self>>),
            quote!(self: Arc<&mut Self>),
        ] {
            assert_eq!(receiver(owned.clone()), (true, true), "{owned}");
        }
        for shared in [
            quote!(self: Arc<&Self>),
            quote!(self: Arc<Pin<&Self>>),
            quote!(self: Pin<Arc<&'a Self>>),
        ] {
            assert_eq!(receiver(shared.clone()), (true, false), "{shared}");
        }
        for borrowed in [
            quote!(&self),
            quote!(&mut self),
            quote!(self: &Self),
            quote!(self: &mut Self),
            quote!(self: (&Self)),
            quote!(self: &Arc<Self>),
            quote!(self: Pin<&mut Self>),
            quote!(self: ::core::pin::Pin<&Self>),
        ] {
            assert_eq!(receiver(borrowed.clone()), (false, false), "{borrowed}");
        }
    }

    #[test]
    fn a_send_service_repeats_conditions_and_lints_of_a_parameter() {
        let actual = declaration(
            quote!(send),
            &quote! {
                trait Store {
                    async fn save(
                        #[cfg(a)] self,
                        #[cfg(b)] #[allow(unused)] #[cfg_attr(c, cfg(d))] #[other] key: u64,
                        #[cfg(e)] #[expect(unused)] #[cfg_attr(expect, expect(unused))] _: String
                    ) {}
                }
            },
        );
        let expected = quote! {
            trait Store:
                ::efekt::Service<StoreKey, ServiceKey = StoreKey> + ::core::marker::Sync
            {
                fn save(
                    #[cfg(a)] self,
                    #[cfg(b)] #[allow(unused)] #[cfg_attr(c, cfg(d))] #[other] key: u64,
                    #[cfg(e)] #[allow(unused)] #[cfg_attr(expect, allow(unused))]
                    __efekt_parameter2: String
                ) -> impl ::core::future::Future<Output = ()> + ::core::marker::Send
                where
                    Self: ::core::marker::Send
                {
                    async move {
                        #[cfg(a)]
                        let _ = &self;
                        #[cfg(b)]
                        #[allow(unused)]
                        #[cfg_attr(c, cfg(d))]
                        let key = key;
                        #[cfg(e)]
                        #[cfg_attr(expect, allow(unused))]
                        let __efekt_parameter2 = __efekt_parameter2;
                        #[cfg(e)]
                        #[expect(unused)]
                        #[cfg_attr(expect, expect(unused))]
                        let _ = __efekt_parameter2;
                        let __efekt_result: () = match () { () => {} }; #[allow(unreachable_code)] return __efekt_result;
                    }
                }
            }
        };

        assert_eq!(actual, compact(expected));
    }

    #[test]
    fn generated_items_share_the_visibility_and_conditions_of_the_service() {
        let items = items(
            quote!(accessor = "db"),
            &quote! {
                #[doc = "Stores users."]
                #[cfg(unix)]
                pub(super) trait Database {}
            },
        );
        let [
            Item::Trait(_),
            Item::Enum(key),
            Item::Trait(accessor),
            Item::Impl(forward),
            Item::Struct(environment),
            Item::Impl(name),
            Item::Impl(other_names),
            Item::Impl(operations),
            Item::Impl(rest),
        ] = &items[..]
        else {
            panic!("unexpected items");
        };

        assert_eq!(compact(&key.vis), "pub(super)");
        assert_eq!(compact(&accessor.vis), "pub(super)");
        assert_eq!(compact(&environment.vis), "pub(super)");
        for attributes in [
            &key.attrs,
            &accessor.attrs,
            &forward.attrs,
            &environment.attrs,
            &name.attrs,
            &other_names.attrs,
            &operations.attrs,
            &rest.attrs,
        ] {
            assert_eq!(compact(&attributes[0]), "#[cfg(unix)]");
        }
        assert_eq!(compact(&key.attrs[2]), "#[allow(clippy::empty_enums)]");
        assert!(compact(accessor).contains("fndb(&self)"));
    }

    #[test]
    fn independent_errors_are_reported_together() {
        let service = syn::parse_quote!(
            trait Repository<T> {}
        );
        let error = expand_trait(quote!(unknown), service).unwrap_err();

        assert_eq!(error.into_iter().count(), 2);
    }

    #[test]
    fn the_annotated_item_survives_an_error() {
        let items = items(
            quote!(unknown),
            &quote!(
                trait Database {}
            ),
        );

        assert!(matches!(&items[..], [Item::Trait(_), Item::Macro(_)]));
    }
}
