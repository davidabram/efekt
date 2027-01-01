use proc_macro2::{Span, TokenStream};
use quote::ToTokens;
use syn::visit_mut::{self, VisitMut};
use syn::{Block, Expr, ExprAwait, ExprParen, Item, Macro, parse_quote, parse_quote_spanned};

use crate::invocation;

/// Lets a body await effects, which run in the environment, as well as futures.
///
/// Every `.await` that belongs to the function is given the environment. Closures and async blocks
/// within the body remain as they are, because they would otherwise borrow the environment without
/// saying so. A macro does not tell how it uses its arguments, so only the arguments of well-known
/// macros are considered.
///
/// In a graded function, every operation is already the argument of a call that only lacks the environment.
pub fn share_environment(body: &mut Block, environment: &TokenStream, is_graded: bool) {
    let mut share = ShareEnvironment {
        environment,
        is_graded,
    };
    share.visit_block_mut(body);
}

struct ShareEnvironment<'a> {
    environment: &'a TokenStream,
    is_graded: bool,
}

impl VisitMut for ShareEnvironment<'_> {
    fn visit_expr_mut(&mut self, expression: &mut Expr) {
        if !matches!(expression, Expr::Async(_) | Expr::Closure(_)) {
            visit_mut::visit_expr_mut(self, expression);
        }
    }

    fn visit_expr_await_mut(&mut self, expression: &mut ExprAwait) {
        visit_mut::visit_expr_await_mut(self, expression);
        let environment = self.environment;
        if self.is_graded
            && let Expr::Call(call) = &mut *expression.base
        {
            call.args.insert(1, parse_quote!(#environment));
            return;
        }
        let mut operation = &*expression.base;
        while let Expr::Paren(ExprParen { attrs, expr, .. }) = operation
            && attrs.is_empty()
        {
            operation = expr;
        }
        let span = generated_before(operation);
        *expression.base = parse_quote_spanned! {span=>
            ::efekt::__private::Perform::perform(#operation, #environment)
        };
    }

    fn visit_macro_mut(&mut self, invocation: &mut Macro) {
        invocation::transform_arguments(invocation, |argument| self.visit_expr_mut(argument));
    }

    fn visit_item_mut(&mut self, _: &mut Item) {}
}

/// The span of generated code that starts where an expression does.
///
/// Lints quote the code of an expression from its first token to its last one, and may replace it.
/// Looking like generated code keeps lints from judging the call as if the user had written it.
fn generated_before(expression: &Expr) -> Span {
    let first = expression.to_token_stream().into_iter().next();
    first
        .map_or_else(Span::call_site, |token| token.span())
        .resolved_at(Span::call_site())
}

#[cfg(test)]
mod tests {
    use quote::quote;

    use super::*;
    use crate::environment::compact;

    fn shared(body: &TokenStream) -> String {
        let mut body = syn::parse2(quote!({ #body })).unwrap();
        share_environment(&mut body, &quote!(environment), false);
        compact(body)
    }

    fn perform(operation: &TokenStream) -> TokenStream {
        quote!(::efekt::__private::Perform::perform(#operation, environment).await)
    }

    #[test]
    fn every_await_of_the_function_is_given_the_environment() {
        let load = perform(&quote!(load(id)));
        let nested = perform(&quote!(save(&#load?)));

        for (body, expected) in [
            (quote!(load(id).await), quote!(#load)),
            (
                quote!(let user = load(id).await?;),
                quote!(let user = #load?;),
            ),
            (quote!(save(&load(id).await?).await), quote!(#nested)),
            (quote!((load(id)).await), quote!(#load)),
            (
                quote!(if load(id).await { 1 } else { 2 }),
                quote!(if #load { 1 } else { 2 }),
            ),
            (
                quote!(for id in ids {
                    users.push(load(id).await?);
                }),
                quote!(for id in ids { users.push(#load?); }),
            ),
            (
                quote!(match load(id).await {
                    Ok(user) => load(id).await,
                    _ => user,
                }),
                quote!(match #load { Ok(user) => #load, _ => user, }),
            ),
        ] {
            assert_eq!(shared(&body), compact(quote!({ #expected })));
        }
    }

    #[test]
    fn other_bodies_remain_as_they_are() {
        for body in [
            quote!(async { load(id).await }),
            quote!(async move { load(id).await }),
            quote!(|id| async move { load(id).await }),
            quote!(async |id| load(id).await),
            quote!(
                async fn inner(id: u64) {
                    load(id).await
                }
            ),
            quote!(impl Load for User { async fn load(&self) { load(id).await } }),
        ] {
            assert_eq!(shared(&body), compact(quote!({ #body })));
        }
    }

    #[test]
    fn standard_macros_keep_their_syntax() {
        let load = perform(&quote!(load(id)));

        for (body, expected) in [
            (
                quote!(assert!(ready, "{id}",);),
                quote!(assert!(ready, "{id}",);),
            ),
            (quote!(assert!(ready,);), quote!(assert!(ready,);)),
            (
                quote!(debug_assert!(load(id).await, "{}", load(id).await);),
                quote!(debug_assert!(#load, "{}", #load);),
            ),
            (
                quote!(::core::assert!(load(id).await?);),
                quote!(::core::assert!(
                    #load?,
                    "assertion failed: {}",
                    ::core::stringify!(load(id).await?)
                );),
            ),
            (
                quote!(matches!(load(id).await, | A | B { c: 1.. } if load(id).await,)),
                quote!(matches!(#load, | A | B { c: 1.. } if #load,)),
            ),
            (
                quote!(std::matches!(load(id).await, Some(_))),
                quote!(std::matches!(#load, Some(_))),
            ),
            (
                quote!(alloc::vec![load(id).await,]),
                quote!(alloc::vec![#load,]),
            ),
            (
                quote!(::std::vec![0; load(id).await]),
                quote!(::std::vec![0; #load]),
            ),
            (quote!(vec![]), quote!(vec![])),
        ] {
            assert_eq!(shared(&body), compact(quote!({ #expected })));
        }
    }

    #[test]
    fn the_arguments_of_well_known_macros_belong_to_the_function() {
        let load = perform(&quote!(load(id)));

        assert_eq!(
            shared(&quote!(println!("{} {user}", 1, user = load(id).await);)),
            compact(quote!({
                println!("{} {user}", 1, user = #load);
            })),
        );
        assert_eq!(
            shared(&quote!(vec![vec![load(id).await?], Vec::new()])),
            compact(quote!({ vec![vec![#load?], Vec::new()] })),
        );
        assert_eq!(
            shared(&quote!(vec![load(id).await?; load(id).await])),
            compact(quote!({ vec![#load?; #load] })),
        );
        for body in [
            quote!(select! { user = load(id).await => user }),
            quote!(join!(load(id).await)),
            quote!(custom::vec![load(id).await]),
            quote!(::vec![load(id).await]),
            quote!(std::vec::vec![load(id).await]),
            quote!(matches!(load(id).await)),
        ] {
            assert_eq!(shared(&body), compact(quote!({ #body })));
        }
    }
}
