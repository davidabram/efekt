//! What is known about the macros that a function invokes.
//!
//! A procedural macro receives an invocation as tokens and cannot resolve which macro it names. A
//! name of the standard library is taken at its word, with or without the path of the crate.

use proc_macro2::TokenStream;
use quote::{ToTokens, quote};
use syn::parse::ParseStream;
use syn::punctuated::Punctuated;
use syn::{Expr, Macro, Pat, Path, Token};

const CRATES: [&str; 3] = ["alloc", "core", "std"];

/// Macros that evaluate a list of expressions as part of the function that invokes them.
const EXPRESSIONS: [&str; 16] = [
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
    "write",
    "writeln",
];

/// Returns whether a path names a macro that never completes.
pub fn is_diverging(path: &Path) -> bool {
    is_standard(path, &["panic", "todo", "unimplemented", "unreachable"])
}

/// Returns whether a path names a macro whose arguments are expressions.
pub fn is_known(path: &Path) -> bool {
    let others = ["assert", "debug_assert", "matches", "vec", "dbg"];
    is_standard(path, &EXPRESSIONS) || is_standard(path, &others)
}

/// Returns whether a path names one of these macros of the standard library.
pub fn is_standard(path: &Path, names: &[&str]) -> bool {
    let is_one_of = |names: &[&str], index: usize| {
        let segment = &path.segments[index];
        segment.arguments.is_none() && names.iter().any(|name| segment.ident == name)
    };
    match path.segments.len() {
        1 => path.leading_colon.is_none() && is_one_of(names, 0),
        2 => is_one_of(&CRATES, 0) && is_one_of(names, 1),
        _ => false,
    }
}

/// Applies a transformation to each expression among the arguments of a macro.
///
/// Returns whether the macro is known. The arguments of other macros remain as they are.
pub fn transform_arguments(invocation: &mut Macro, mut transform: impl FnMut(&mut Expr)) -> bool {
    let is = |names| is_standard(&invocation.path, names);
    let transformed = if is(&EXPRESSIONS) {
        invocation.parse_body_with(|input: ParseStream| list(input, &mut transform))
    } else if is(&["assert", "debug_assert"]) {
        invocation.parse_body_with(|input: ParseStream| assertion(input, &mut transform))
    } else if is(&["matches"]) {
        invocation.parse_body_with(|input: ParseStream| pattern_match(input, &mut transform))
    } else if is(&["vec"]) {
        invocation.parse_body_with(|input: ParseStream| elements(input, &mut transform))
    } else {
        return false;
    };
    transformed.map(|tokens| invocation.tokens = tokens).is_ok()
}

fn expression(
    input: ParseStream,
    transform: &mut impl FnMut(&mut Expr),
) -> syn::Result<TokenStream> {
    let mut expression = input.parse()?;
    transform(&mut expression);
    Ok(expression.into_token_stream())
}

/// `a, b, name = c`
fn list(input: ParseStream, transform: &mut impl FnMut(&mut Expr)) -> syn::Result<TokenStream> {
    let mut list = Punctuated::<Expr, Token![,]>::parse_terminated(input)?;
    list.iter_mut().for_each(transform);
    Ok(list.into_token_stream())
}

/// `a, b, c` or `element; length`
fn elements(input: ParseStream, transform: &mut impl FnMut(&mut Expr)) -> syn::Result<TokenStream> {
    let ahead = input.fork();
    if ahead.parse::<Expr>().is_err() || !ahead.peek(Token![;]) {
        return list(input, transform);
    }
    let element = expression(input, transform)?;
    let semicolon: Token![;] = input.parse()?;
    let length = expression(input, transform)?;
    Ok(quote!(#element #semicolon #length))
}

/// `condition` or `condition, "message {}", a, b`
///
/// Without a message, an assertion quotes its condition, which has to remain what the user wrote.
fn assertion(
    input: ParseStream,
    transform: &mut impl FnMut(&mut Expr),
) -> syn::Result<TokenStream> {
    let tokens: TokenStream = input.fork().parse()?;
    let original = input.fork().parse::<Expr>()?.into_token_stream();
    let condition = expression(input, transform)?;
    let comma: Option<Token![,]> = input.parse()?;
    if !input.is_empty() {
        let message = list(input, transform)?;
        return Ok(quote!(#condition #comma #message));
    }
    if condition.to_string() == original.to_string() {
        return Ok(tokens);
    }
    let length = tokens.clone().into_iter().count() - usize::from(comma.is_some());
    let quoted = tokens.into_iter().take(length);
    Ok(quote!(#condition, "assertion failed: {}", ::core::stringify!(#(#quoted)*)))
}

/// `value, pattern` or `value, pattern if guard`
fn pattern_match(
    input: ParseStream,
    transform: &mut impl FnMut(&mut Expr),
) -> syn::Result<TokenStream> {
    let value = expression(input, transform)?;
    let comma: Token![,] = input.parse()?;
    let pattern = Pat::parse_multi_with_leading_vert(input)?;
    let keyword: Option<Token![if]> = input.parse()?;
    let guard = keyword.map(|_| expression(input, transform)).transpose()?;
    let end: Option<Token![,]> = input.parse()?;
    Ok(quote!(#value #comma #pattern #keyword #guard #end))
}
