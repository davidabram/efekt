//! What is known about the macros that a function invokes.
//!
//! A procedural macro receives an invocation as tokens and cannot resolve which macro it names. The
//! names of the standard library are taken at their word.

use quote::{ToTokens, quote};
use syn::parse::ParseStream;
use syn::punctuated::Punctuated;
use syn::{Expr, Macro, Token};

/// Standard macros that evaluate a list of expressions as part of the function that invokes them.
const EXPRESSIONS: [&str; 17] = [
    "assert_eq",
    "assert_ne",
    "debug_assert_eq",
    "debug_assert_ne",
    "eprint",
    "eprintln",
    "format",
    "format_args",
    "panic",
    "print",
    "println",
    "todo",
    "unimplemented",
    "unreachable",
    "vec",
    "write",
    "writeln",
];

/// Applies a transformation to each expression among the arguments of a macro.
///
/// Returns whether the macro is known. The arguments of other macros remain as they are.
pub fn transform_arguments(invocation: &mut Macro, mut transform: impl FnMut(&mut Expr)) -> bool {
    let is_known = |name| EXPRESSIONS.iter().any(|known| name == known);
    if !invocation.path.get_ident().is_some_and(is_known) {
        return false;
    }
    let list = Punctuated::<Expr, Token![,]>::parse_terminated;
    if let Ok(mut arguments) = invocation.parse_body_with(list) {
        arguments.iter_mut().for_each(transform);
        invocation.tokens = arguments.into_token_stream();
    } else if let Ok((mut element, semicolon, mut length)) = invocation.parse_body_with(repeat) {
        transform(&mut element);
        transform(&mut length);
        invocation.tokens = quote!(#element #semicolon #length);
    } else {
        return false;
    }
    true
}

/// Parses the arguments of `vec![element; length]`.
fn repeat(input: ParseStream) -> syn::Result<(Expr, Token![;], Expr)> {
    Ok((input.parse()?, input.parse()?, input.parse()?))
}
