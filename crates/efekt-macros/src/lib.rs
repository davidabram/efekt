//! Procedural macros for `efekt`.
//!
//! Use them through `efekt`, which documents them. The generated code refers to that crate.

mod capture;
mod effect;
mod environment;
mod exit;
mod flow;
mod grade;
mod invocation;
mod names;
mod number;
mod operations;
mod perform;
mod requirements;
mod service;
mod symbols;
mod tokens;

use proc_macro::TokenStream;

#[expect(missing_docs, reason = "documented where `efekt` exports it")]
#[proc_macro_attribute]
pub fn effect(options: TokenStream, item: TokenStream) -> TokenStream {
    effect::expand(options.into(), item.into()).into()
}

#[expect(missing_docs, reason = "documented where `efekt` exports it")]
#[proc_macro_attribute]
pub fn service(options: TokenStream, item: TokenStream) -> TokenStream {
    service::expand(options.into(), item.into()).into()
}

#[expect(missing_docs, reason = "documented where `efekt` exports it")]
#[proc_macro]
pub fn grade(contract: TokenStream) -> TokenStream {
    grade::expand(contract.into()).into()
}

#[expect(missing_docs, reason = "documented where `efekt` exports it")]
#[proc_macro_derive(Environment, attributes(provides))]
pub fn environment(item: TokenStream) -> TokenStream {
    environment::expand(item.into()).into()
}
