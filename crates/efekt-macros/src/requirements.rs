use proc_macro2::Span;
use quote::ToTokens;
use syn::punctuated::Punctuated;
use syn::spanned::Spanned;
use syn::{Attribute, Error, ItemUse, Meta, Path, PathArguments, Token, parse_quote_spanned};

use crate::names::Names;

/// The services that a function requires.
#[derive(Default)]
pub struct Requirements {
    /// Items that bring the services into scope, so that a body can call their methods.
    pub imports: Vec<ItemUse>,
    /// The traits that the environment has to implement.
    pub accessor_traits: Vec<Path>,
}

impl Requirements {
    /// Removes every `#[requires(...)]` from the attributes of a function.
    pub fn take(attributes: &mut Vec<Attribute>) -> syn::Result<Self> {
        let mut requirements = Self::default();
        let mut names = Vec::new();
        for attribute in
            attributes.extract_if(.., |attribute| attribute.path().is_ident("requires"))
        {
            for service in parse(&attribute)? {
                let name = service.to_token_stream().to_string().replace(' ', "");
                if names.contains(&name) {
                    let message = format!("`{name}` is required more than once");
                    return Err(Error::new_spanned(service, message));
                }
                names.push(name);
                let accessor_trait = accessor_trait(service.clone());
                requirements.accessor_traits.push(accessor_trait);
                requirements.imports.push(import(&service));
            }
        }
        Ok(requirements)
    }
}

fn parse(attribute: &Attribute) -> syn::Result<Punctuated<Path, Token![,]>> {
    let expected = "expected services, as in `#[requires(Database, Mailer)]`";
    let Meta::List(list) = &attribute.meta else {
        return Err(Error::new_spanned(&attribute.meta, expected));
    };
    let services = list.parse_args_with(Punctuated::<Path, Token![,]>::parse_terminated)?;
    if services.is_empty() {
        return Err(Error::new_spanned(&attribute.meta, expected));
    }
    for service in &services {
        if let Some(segment) = service
            .segments
            .iter()
            .find(|segment| !matches!(segment.arguments, PathArguments::None))
        {
            return Err(Error::new_spanned(
                &segment.arguments,
                "a service has no generic arguments",
            ));
        }
    }
    Ok(services)
}

fn import(service: &Path) -> ItemUse {
    let start = service.span().resolved_at(Span::call_site());
    parse_quote_spanned! {start=>
        #[allow(unused_imports)]
        use #service as _;
    }
}

/// Turns `domain::Database` into `domain::HasDatabase`.
fn accessor_trait(mut service: Path) -> Path {
    if let Some(last) = service.segments.last_mut() {
        last.ident = Names::accessor_trait(&last.ident);
    }
    service
}

#[cfg(test)]
mod tests {
    use syn::parse_quote;

    use super::*;
    use crate::environment::compact;

    fn accessor_traits(mut attributes: Vec<Attribute>) -> syn::Result<Vec<String>> {
        let requirements = Requirements::take(&mut attributes)?;
        assert!(
            attributes
                .iter()
                .all(|attribute| attribute.path().is_ident("doc")),
        );
        assert_eq!(
            requirements.imports.len(),
            requirements.accessor_traits.len(),
        );
        Ok(requirements
            .accessor_traits
            .into_iter()
            .map(compact)
            .collect())
    }

    #[test]
    fn requirements_name_accessor_traits_next_to_their_services() {
        let actual = accessor_traits(parse_quote! {
            #[doc = "Loads a user."]
            #[requires(Database, domain::Mailer,)]
            #[doc = "Slowly."]
            #[requires(::domain::HTTPClient, r#Raw, other::Database)]
        });

        assert_eq!(
            actual.unwrap(),
            [
                "HasDatabase",
                "domain::HasMailer",
                "::domain::HasHTTPClient",
                "HasRaw",
                "other::HasDatabase",
            ],
        );
    }

    #[test]
    fn malformed_requirements_are_rejected() {
        for (attributes, expected) in [
            (parse_quote!(#[requires]), "expected services"),
            (parse_quote!(#[requires()]), "expected services"),
            (parse_quote!(#[requires = "Database"]), "expected services"),
            (
                parse_quote!(#[requires(Database<T>)]),
                "no generic arguments",
            ),
            (parse_quote!(#[requires("Database")]), "expected identifier"),
            (parse_quote!(#[requires(Database Mailer)]), "expected `,`"),
            (
                parse_quote!(#[requires(a::Database, a::Database)]),
                "`a::Database` is required more than once",
            ),
            (
                parse_quote!(#[requires(Database)] #[requires(Database)]),
                "`Database` is required more than once",
            ),
        ] {
            let actual = accessor_traits(attributes).unwrap_err().to_string();
            assert!(actual.contains(expected), "{actual}");
        }
    }
}
