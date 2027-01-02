//! Lets the body of an `async fn` leave a block instead of a function.

use proc_macro2::{Span, TokenStream, TokenTree};
use quote::{ToTokens, quote};
use syn::spanned::Spanned;
use syn::visit_mut::{self, VisitMut};
use syn::{Block, Expr, ExprReturn, ExprTry, Item, Lifetime, Macro, Type, parse_quote};

use crate::capture::ElideImplTrait;
use crate::{invocation, names};

/// Standard macros that contain no `return` unless their arguments do.
const INERT: [&str; 13] = [
    "cfg",
    "column",
    "compile_error",
    "concat",
    "dbg",
    "env",
    "file",
    "include_bytes",
    "include_str",
    "line",
    "module_path",
    "option_env",
    "stringify",
];

/// The body of a function that ends by leaving a block.
pub struct Exits {
    /// The label of the block, if the body leaves it early.
    pub label: Option<Lifetime>,
    /// The body, in which jumps replace every `return` and `?`.
    pub body: Block,
}

impl Exits {
    /// Replaces the exits of a body, whose function returns a `result` that contains an `error`.
    ///
    /// The block then ends in the same way as the function would, without being a future of its own.
    /// Returns nothing if the body has to remain a function, because it invokes a macro that might
    /// contain a `return`. In a graded function, something else proves that there is none.
    ///
    /// `?` remains an operator, so that it converts the same types and reports the same errors as
    /// everywhere else. It moves into a closure that receives the value in a variable. The variable
    /// has the span of the operator, without hygiene, because the compiler would otherwise explain
    /// the errors in terms of the generated code. No code of the user is in its scope.
    pub fn find(body: &Block, result: &Type, error: &TokenStream, is_graded: bool) -> Option<Self> {
        let mut error = Type::Verbatim(error.clone());
        if let Ok(parsed) = syn::parse2(error.to_token_stream()) {
            error = parsed;
        }
        ElideImplTrait.visit_type_mut(&mut error);
        let mut replace = ReplaceExits {
            result,
            error: &error,
            label: Lifetime::new("'effect", Span::mixed_site()),
            is_used: false,
            is_certain: true,
            is_graded,
        };
        let mut body = body.clone();
        replace.visit_block_mut(&mut body);
        let label = replace.is_used.then_some(replace.label);
        replace.is_certain.then_some(Self { label, body })
    }
}

struct ReplaceExits<'a> {
    result: &'a Type,
    error: &'a Type,
    label: Lifetime,
    is_used: bool,
    is_certain: bool,
    is_graded: bool,
}

impl VisitMut for ReplaceExits<'_> {
    fn visit_expr_mut(&mut self, expression: &mut Expr) {
        match expression {
            Expr::Async(_) | Expr::Closure(_) => return,
            Expr::TryBlock(_) | Expr::Verbatim(_) => self.is_certain = false,
            _ => visit_mut::visit_expr_mut(self, expression),
        }
        match expression {
            Expr::Return(operation) => *expression = self.leave(operation),
            Expr::Try(operation) => *expression = self.leave_on_failure(operation),
            _ => {}
        }
    }

    fn visit_macro_mut(&mut self, invocation: &mut Macro) {
        if invocation::transform_arguments(invocation, |argument| self.visit_expr_mut(argument)) {
            return;
        }
        let is_inert = invocation::is_standard(&invocation.path, &INERT);
        self.is_certain &= self.is_graded || is_inert && !contains_exit(invocation.tokens.clone());
    }

    fn visit_item_mut(&mut self, _: &mut Item) {}
}

impl ReplaceExits<'_> {
    fn leave(&mut self, operation: &ExprReturn) -> Expr {
        self.is_used = true;
        let Self { label, result, .. } = self;
        let ExprReturn { attrs, expr, .. } = operation;
        let value = expr
            .as_ref()
            .map_or_else(|| quote!(()), ToTokens::to_token_stream);
        parse_quote!(#(#attrs)* break #label ::core::convert::identity::<#result>(#value))
    }

    fn leave_on_failure(&mut self, operation: &ExprTry) -> Expr {
        self.is_used = true;
        let Self { label, error, .. } = self;
        let ExprTry {
            attrs,
            expr,
            question_token,
        } = operation;
        let mut operand = names::variable("operand", Span::call_site());
        operand.set_span(question_token.span());
        let [value, failure] =
            ["value", "failure"].map(|name| names::variable(name, Span::call_site()));
        parse_quote! {
            #(#attrs)*
            match #expr {
                #operand => match (move || -> ::core::result::Result<_, #error> {
                    ::core::result::Result::Ok(#operand #question_token)
                })() {
                    ::core::result::Result::Ok(#value) => #value,
                    #[allow(unreachable_code)]
                    ::core::result::Result::Err(#failure) => {
                        break #label ::core::result::Result::Err(#failure)
                    }
                }
            }
        }
    }
}

fn contains_exit(tokens: TokenStream) -> bool {
    tokens.into_iter().any(|token| match token {
        TokenTree::Group(group) => contains_exit(group.stream()),
        TokenTree::Ident(ident) => ident == "return",
        TokenTree::Punct(punct) => punct.as_char() == '?',
        TokenTree::Literal(_) => false,
    })
}
