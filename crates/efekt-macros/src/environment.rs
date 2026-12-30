use std::collections::HashSet;

use proc_macro2::{Span, TokenStream};
use quote::{ToTokens, quote};
use syn::punctuated::Punctuated;
use syn::spanned::Spanned;
use syn::{Data, DeriveInput, Error, Field, Fields, Ident, Path, Token, parse_quote};

use crate::names;

pub fn expand(item: TokenStream) -> TokenStream {
    syn::parse2(item)
        .and_then(|item| expand_struct(&item))
        .unwrap_or_else(Error::into_compile_error)
}

fn expand_struct(item: &DeriveInput) -> syn::Result<TokenStream> {
    let Data::Struct(data) = &item.data else {
        return Err(unsupported(item));
    };
    let Fields::Named(fields) = &data.fields else {
        return Err(unsupported(item));
    };
    let provisions = provisions(fields.named.iter())?;
    if provisions.is_empty() {
        return Err(Error::new_spanned(
            &item.ident,
            "#[derive(Environment)] needs a field with `#[provides(Service)]`",
        ));
    }
    Ok(provisions
        .into_iter()
        .map(|(field, service)| provide(item, field, &service))
        .collect())
}

fn unsupported(item: &DeriveInput) -> Error {
    Error::new_spanned(
        &item.ident,
        "#[derive(Environment)] can only be applied to a struct with named fields",
    )
}

/// Pairs each annotated field with each service that it provides.
fn provisions<'a>(fields: impl Iterator<Item = &'a Field>) -> syn::Result<Vec<(&'a Field, Path)>> {
    let mut provisions = Vec::new();
    let mut names = HashSet::new();
    let mut errors = Vec::new();
    for field in fields {
        for attribute in &field.attrs {
            if !attribute.path().is_ident("provides") {
                continue;
            }
            match attribute.parse_args_with(Punctuated::<Path, Token![,]>::parse_terminated) {
                Ok(services) if services.is_empty() => {
                    errors.push(Error::new_spanned(attribute, "expected a service"));
                }
                Ok(services) => {
                    provisions.extend(services.into_iter().map(|service| (field, service)));
                }
                Err(error) => errors.push(error),
            }
        }
    }
    for (_, service) in &provisions {
        let name = compact(service);
        if !names.insert(name.clone()) {
            errors.push(Error::new_spanned(
                service,
                format!("`{name}` is provided more than once"),
            ));
        }
    }
    match errors.into_iter().reduce(|mut all, error| {
        all.combine(error);
        all
    }) {
        Some(errors) => Err(errors),
        None => Ok(provisions),
    }
}

/// Formats tokens without spaces.
pub fn compact(tokens: impl ToTokens) -> String {
    tokens.to_token_stream().to_string().replace(' ', "")
}

/// Implements `Provides` for one service, requiring only that the field implements that service.
///
/// The bound of the type alias is what resolves `ServiceKey`. The key is then projected from the
/// environment, because the compiler only tells keys apart if they are projected from a local type.
fn provide(item: &DeriveInput, field: &Field, service: &Path) -> TokenStream {
    let name = &item.ident;
    let Field { ident, ty, .. } = field;
    let mut generics = item.generics.clone();
    generics
        .make_where_clause()
        .predicates
        .push(parse_quote!(#ty: #service));
    let (impl_generics, type_generics, where_clause) = generics.split_for_impl();
    let key = Ident::new("ServiceKey", service.span());
    let env = names::variable("env", Span::call_site());
    quote! {
        const _: () = {
            #[allow(type_alias_bounds)]
            type __Key<__Service: #service> = __Service::#key;

            #[automatically_derived]
            #[allow(trivial_bounds)]
            impl #impl_generics ::efekt::Provides<__Key<#name #type_generics>>
                for #name #type_generics
            #where_clause
            {
                type Provided = #ty;

                fn provided(#env: &Self) -> &#ty {
                    &#env.#ident
                }
            }
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn errors(item: TokenStream) -> Vec<String> {
        let item = syn::parse2(item).unwrap();
        let errors = expand_struct(&item).unwrap_err();
        errors.into_iter().map(|error| error.to_string()).collect()
    }

    #[test]
    fn an_implementation_adds_only_the_bound_of_its_own_field() {
        let actual = expand(quote! {
            struct App<'a, D: Debug = (), const N: usize = 1>
            where
                D: 'a,
            {
                #[provides(domain::Database)]
                database: D,
                config: &'a [u8; N],
            }
        });
        let expected = quote! {
            const _: () = {
                #[allow(type_alias_bounds)]
                type __Key<__Service: domain::Database> = __Service::ServiceKey;

                #[automatically_derived]
                #[allow(trivial_bounds)]
                impl<'a, D: Debug, const N: usize> ::efekt::Provides<__Key<App<'a, D, N>>>
                    for App<'a, D, N>
                where
                    D: 'a,
                    D: domain::Database
                {
                    type Provided = D;

                    fn provided(__efekt_env: &Self) -> &D {
                        &__efekt_env.database
                    }
                }
            };
        };

        assert_eq!(compact(actual), compact(expected));
    }

    #[test]
    fn a_field_can_provide_several_services() {
        let item = syn::parse_quote! {
            struct App {
                #[provides(Database, domain::Mailer)]
                #[provides(Clock)]
                platform: Platform,
                other: u8,
            }
        };
        let DeriveInput {
            data: Data::Struct(data),
            ..
        } = &item
        else {
            panic!("not a struct");
        };
        let services: Vec<_> = provisions(data.fields.iter())
            .unwrap()
            .into_iter()
            .map(|(_, service)| compact(service))
            .collect();

        assert_eq!(services, ["Database", "domain::Mailer", "Clock"]);
    }

    #[test]
    fn independent_errors_are_reported_together() {
        assert_eq!(
            errors(quote! {
                struct App {
                    #[provides(Database)]
                    primary: Primary,
                    #[provides]
                    malformed: (),
                    #[provides(Database, domain::Mailer, domain::Mailer)]
                    secondary: Secondary,
                }
            }),
            [
                "expected attribute arguments in parentheses: #[provides(...)]",
                "`Database` is provided more than once",
                "`domain::Mailer` is provided more than once",
            ],
        );
    }

    #[test]
    fn unsupported_items_are_rejected() {
        for item in [
            quote!(
                struct App;
            ),
            quote!(
                struct App(#[provides(Database)] D);
            ),
            quote!(
                enum App {}
            ),
            quote!(union App { #[provides(Database)] database: u8 }),
        ] {
            assert_eq!(
                errors(item),
                ["#[derive(Environment)] can only be applied to a struct with named fields"],
            );
        }
    }
}
