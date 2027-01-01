use heck::ToSnakeCase;
use proc_macro2::{Ident, Span, TokenStream, TokenTree};
use quote::format_ident;
use syn::ext::IdentExt;

const PREFIX: &str = "__efekt_";

/// Requires that code of the user contains none of the names that the generated code has.
///
/// Some variables have the same origin as a variable of the user, so that they have the same scope. They are
/// the proof for what a name means. Hygiene cannot keep the user from declaring another one.
pub fn check_reserved(code: TokenStream) -> syn::Result<()> {
    for token in code {
        match token {
            TokenTree::Group(group) => check_reserved(group.stream())?,
            TokenTree::Ident(name) if name.unraw().to_string().starts_with(PREFIX) => {
                let message = format!(
                    "names that begin with `{PREFIX}` are reserved for the code that `#[effect]` generates"
                );
                return Err(syn::Error::new(name.span(), message));
            }
            TokenTree::Ident(_) | TokenTree::Punct(_) | TokenTree::Literal(_) => {}
        }
    }
    Ok(())
}

/// Names a variable of the generated code, which is reported at `span`.
///
/// Hygiene keeps the variable apart from the variables of the user, but not from constants, statics
/// and unit structs. A macro finds those where it is invoked, and a pattern that has the name of a
/// constant compares with it instead of binding a variable. The prefix is what avoids that.
pub fn variable(name: &str, span: Span) -> Ident {
    format_ident!("{PREFIX}{name}", span = Span::mixed_site().located_at(span))
}

/// The identifiers that `#[service]` generates for a trait.
pub struct Names {
    /// `DatabaseKey`
    pub key: Ident,
    /// `HasDatabase`
    pub accessor_trait: Ident,
    /// `database`
    pub accessor: Ident,
    /// `__TrackedDatabase`, which provides the operations of the service.
    pub environment: Ident,
    /// `__DatabaseOperations`, whose methods return the operations of the service.
    pub operations: Ident,
}

impl Names {
    pub fn new(service: &Ident, accessor: Option<Ident>) -> syn::Result<Self> {
        let name = service.unraw();
        Ok(Self {
            key: format_ident!("{name}Key", span = service.span()),
            accessor_trait: Self::accessor_trait(service),
            accessor: match accessor {
                Some(accessor) => accessor,
                None => default_accessor(&name)?,
            },
            environment: format_ident!("__Tracked{name}", span = service.span()),
            operations: format_ident!("__{name}Operations", span = service.span()),
        })
    }

    pub fn accessor_trait(service: &Ident) -> Ident {
        format_ident!("Has{}", service.unraw(), span = service.span())
    }
}

fn default_accessor(service: &Ident) -> syn::Result<Ident> {
    let name = service.to_string().to_snake_case();
    syn::parse_str::<Ident>(&name)
        .map(|_| Ident::new(&name, service.span()))
        .map_err(|_| {
            syn::Error::new(
                service.span(),
                format!(
                    "`{name}` cannot name the accessor of `{service}`; \
                     choose a name with `#[service(accessor = \"...\")]`"
                ),
            )
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(service: &str) -> syn::Result<[String; 3]> {
        let names = Names::new(&syn::parse_str(service)?, None)?;
        Ok([names.key, names.accessor_trait, names.accessor].map(|name| name.to_string()))
    }

    #[test]
    fn names_follow_from_the_service() {
        for (service, key, accessor_trait, accessor) in [
            ("Database", "DatabaseKey", "HasDatabase", "database"),
            (
                "UserRepository",
                "UserRepositoryKey",
                "HasUserRepository",
                "user_repository",
            ),
            (
                "HttpClient",
                "HttpClientKey",
                "HasHttpClient",
                "http_client",
            ),
            (
                "HTTPClient",
                "HTTPClientKey",
                "HasHTTPClient",
                "http_client",
            ),
            ("S3Storage", "S3StorageKey", "HasS3Storage", "s3_storage"),
            ("r#Raw", "RawKey", "HasRaw", "raw"),
        ] {
            assert_eq!(names(service).unwrap(), [key, accessor_trait, accessor]);
        }
    }

    #[test]
    fn an_override_changes_only_the_accessor() {
        let accessor = syn::parse_str("db").unwrap();
        let names = Names::new(&syn::parse_str("Database").unwrap(), Some(accessor)).unwrap();

        assert_eq!(names.accessor, "db");
        assert_eq!(names.accessor_trait, "HasDatabase");
        assert_eq!(names.key, "DatabaseKey");
    }

    #[test]
    fn a_keyword_cannot_name_an_accessor() {
        let error = names("Type").unwrap_err().to_string();

        assert_eq!(
            error,
            "`type` cannot name the accessor of `Type`; \
             choose a name with `#[service(accessor = \"...\")]`",
        );
    }
}
