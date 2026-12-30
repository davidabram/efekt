//! Moves the parameters and the body of an `async fn` into a future without changing when values are
//! dropped.

use std::mem;

use proc_macro2::{Group, Span, TokenStream, TokenTree};
use quote::{ToTokens, TokenStreamExt, quote};
use syn::ext::IdentExt;
use syn::visit_mut::{self, VisitMut};
use syn::{
    Attribute, Block, Expr, ExprReturn, Ident, Item, Pat, PatIdent, PatType, Type, parse_quote,
    parse_quote_spanned,
};

use crate::names;

/// Embeds the body of an `async fn` in the block that rebinds its parameters.
///
/// The body remains a block of its own, because the edition of a block decides when the temporaries
/// of its last expression are dropped, and the block around it has the edition of this crate. The
/// `match` keeps the compiler from reporting the braces of the body as unnecessary, without hiding
/// such reports about braces within the body.
///
/// The compiler does not tell the body of a future which type it should return. Stating the type
/// allows the same coercions as in an `async fn`, and reports mismatches where they occur.
pub fn isolate(body: &mut Block, output: &Type) -> TokenStream {
    let mut output = output.clone();
    ElideImplTrait.visit_type_mut(&mut output);
    StateReturnType(&output).visit_block_mut(body);
    let result = names::variable("result", Span::call_site());
    quote! {
        let #result: #output = match () {
            () => #body
        };
        #[allow(unreachable_code)]
        return #result;
    }
}

/// Replaces `impl Trait`, which only a signature can contain, by `_`.
pub struct ElideImplTrait;

impl VisitMut for ElideImplTrait {
    fn visit_type_mut(&mut self, ty: &mut Type) {
        if let Type::ImplTrait(_) = ty {
            *ty = parse_quote!(_);
        } else {
            visit_mut::visit_type_mut(self, ty);
        }
    }
}

/// States the type of the values that a body returns early.
///
/// A call keeps the temporaries of its argument alive for as long as the `return` would.
struct StateReturnType<'a>(&'a Type);

impl VisitMut for StateReturnType<'_> {
    fn visit_expr_mut(&mut self, expression: &mut Expr) {
        if !matches!(expression, Expr::Async(_) | Expr::Closure(_)) {
            visit_mut::visit_expr_mut(self, expression);
        }
    }

    fn visit_expr_return_mut(&mut self, expression: &mut ExprReturn) {
        visit_mut::visit_expr_return_mut(self, expression);
        if let Some(value) = &mut expression.expr {
            let output = self.0;
            let span = expression.return_token.span;
            **value = parse_quote_spanned!(span=> ::core::convert::identity::<#output>(#value));
        }
    }

    fn visit_item_mut(&mut self, _: &mut Item) {}
}

/// Binds a parameter inside the future, so that it lives as long as it does in an `async fn`.
///
/// Lint attributes of a parameter apply to its pattern, so they move into the future with it. The
/// parameter that stays behind allows what the pattern is expected to violate, because the compiler
/// would otherwise check the expectation twice.
pub fn parameter(index: usize, parameter: &mut PatType) -> TokenStream {
    let remaining = parameter.attrs.iter().map(allow_expected).collect();
    let attributes = mem::replace(&mut parameter.attrs, remaining);
    let conditions = parameter
        .attrs
        .iter()
        .filter(|attribute| is_condition(attribute));
    let (name, capture) = match &*parameter.pat {
        Pat::Ident(PatIdent {
            by_ref: None,
            subpat: None,
            ident,
            ..
        }) if !ident.to_string().starts_with('_') => (ident.clone(), None),
        _ => {
            let name = names::variable(&format!("parameter{index}"), Span::call_site());
            let capture = quote!(#(#conditions)* let #name = #name;);
            (name, Some(capture))
        }
    };
    let pattern = mem::replace(&mut *parameter.pat, parse_quote!(#name));
    let attributes = attributes
        .iter()
        .filter(|attribute| is_condition(attribute) || is_lint(attribute));
    quote! {
        #capture
        #(#attributes)*
        let #pattern = #name;
    }
}

/// Returns whether an attribute can remove a parameter, and has to remove its uses as well.
pub fn is_condition(attribute: &Attribute) -> bool {
    is_named(attribute, "cfg") || is_named(attribute, "cfg_attr")
}

/// Returns whether an attribute has a name, which can be a raw identifier.
pub fn is_named(attribute: &Attribute, name: &str) -> bool {
    let ident = attribute.path().get_ident();
    ident.is_some_and(|ident| ident.unraw() == name)
}

/// Returns whether an attribute sets the level of a lint.
fn is_lint(attribute: &Attribute) -> bool {
    let levels = ["allow", "deny", "expect", "forbid", "warn"];
    levels.iter().any(|name| is_named(attribute, name))
}

/// Replaces `expect` by `allow`, also if the attribute is conditional.
pub fn allow_expected(attribute: &Attribute) -> Attribute {
    let mut attribute = attribute.clone();
    if is_condition(&attribute) || is_lint(&attribute) {
        let meta = allow_expected_in(attribute.meta.to_token_stream());
        attribute.meta = parse_quote!(#meta);
    }
    attribute
}

fn allow_expected_in(tokens: TokenStream) -> TokenStream {
    let mut tokens = tokens.into_iter().peekable();
    let mut allowed = TokenStream::new();
    while let Some(token) = tokens.next() {
        let has_arguments = matches!(tokens.peek(), Some(TokenTree::Group(_)));
        allowed.append(match token {
            TokenTree::Ident(name) if name == "expect" && has_arguments => {
                Ident::new("allow", name.span()).into()
            }
            TokenTree::Group(group) => {
                let mut inner = Group::new(group.delimiter(), allow_expected_in(group.stream()));
                inner.set_span(group.span());
                inner.into()
            }
            token => token,
        });
    }
    allowed
}
