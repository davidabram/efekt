use proc_macro2::{Span, TokenStream, TokenTree};
use quote::{ToTokens, format_ident, quote, quote_spanned};
use syn::parse::{Parse, ParseStream, Parser};
use syn::spanned::Spanned;
use syn::visit_mut::{self, VisitMut};
use syn::{
    Attribute, Block, Error, FnArg, GenericArgument, Ident, ItemFn, LitStr, PatIdent, Path,
    PathArguments, ReturnType, Signature, Token, Type, parse_quote,
};

use crate::capture;
use crate::exit::Exits;
use crate::flow::Flow;
use crate::grade::Grade;
use crate::number::Constant;
use crate::requirements::Requirements;
use crate::symbols::{self, Symbols};
use crate::{names, perform};

pub fn expand(options: TokenStream, item: TokenStream) -> TokenStream {
    let result = match (Options::parse(options), syn::parse2(item)) {
        (Ok(options), Ok(function)) => expand_function(options, function),
        (Err(mut error), Err(other)) => {
            error.combine(other);
            Err(error)
        }
        (Err(error), _) | (_, Err(error)) => Err(error),
    };
    result.unwrap_or_else(Error::into_compile_error)
}

#[derive(Default)]
struct Options {
    environment: Option<Environment>,
}

/// How a function refers to its environment.
struct Environment {
    /// The variable in the body.
    variable: Ident,
    /// The type parameter of the function, if it declares one for the environment.
    parameter: Option<Ident>,
}

impl Default for Environment {
    fn default() -> Self {
        Self {
            variable: Ident::new("env", Span::call_site()),
            parameter: None,
        }
    }
}

impl Options {
    fn parse(tokens: TokenStream) -> syn::Result<Self> {
        let mut options = Self::default();
        let parser = syn::meta::parser(|option| {
            if !option.path.is_ident("env") {
                return Err(option.error("unsupported effect option; expected `env = \"...\"`"));
            }
            let value: LitStr = option.value()?.parse()?;
            let environment = value.parse().map_err(|_| {
                let message = format!(
                    "`{}` does not name an environment; expected a variable, as in `ctx`, or a \
                     variable and a type parameter, as in `ctx: R`",
                    value.value(),
                );
                Error::new(value.span(), message)
            })?;
            if options.environment.replace(environment).is_some() {
                return Err(option.error("`env` is set more than once"));
            }
            Ok(())
        });
        parser.parse2(tokens)?;
        Ok(options)
    }
}

impl Parse for Environment {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let variable = input.parse()?;
        let colon: Option<Token![:]> = input.parse()?;
        let parameter = colon.map(|_| input.parse()).transpose()?;
        Ok(Self {
            variable,
            parameter,
        })
    }
}

fn expand_function(options: Options, function: ItemFn) -> syn::Result<TokenStream> {
    let ItemFn {
        mut attrs,
        vis,
        mut sig,
        mut block,
        ..
    } = function;
    check_signature(&sig)?;
    let Requirements {
        imports,
        accessor_traits,
    } = Requirements::take(&mut attrs)?;
    let is_used = options.environment.is_some() || !accessor_traits.is_empty();
    let Environment {
        variable,
        parameter,
    } = options.environment.unwrap_or_default();
    let contract = Contract::take(&mut attrs, &mut sig, &variable, &mut block)?;
    let Outcome {
        result,
        output,
        error,
    } = Outcome::parse(&sig)?;
    if is_used {
        check_variable(&variable, &mut sig)?;
    }
    if let Some(parameter) = &parameter {
        check_parameter(parameter, &sig)?;
    }
    let is_named = parameter.is_some();
    let environment = parameter.unwrap_or_else(|| {
        let parameter = format_ident!("__Env");
        sig.generics.params.push(parse_quote!(#parameter));
        parameter
    });
    if !accessor_traits.is_empty() {
        let bounds = &mut sig.generics.make_where_clause().predicates;
        bounds.push(parse_quote!(#environment: #(#accessor_traits)+*));
    }

    sig.asyncness = None;
    sig.output = effect_type(&environment, &output, &error, contract.as_ref());
    let parameters = sig.inputs.iter_mut().enumerate();
    let moves = parameters.filter_map(|(index, parameter)| match parameter {
        FnArg::Typed(parameter) => Some(capture::parameter(index, parameter)),
        FnArg::Receiver(_) => None,
    });
    let moves: TokenStream = moves.collect();
    let owned = names::variable("environment", result.span());
    let outcome = names::variable("result", Span::call_site());
    let is_used = is_used || mentions(block.to_token_stream(), &variable);
    let bindings = |borrowed: &TokenStream| {
        let variable = is_used.then(|| {
            let environment = if contract.is_some() {
                track(borrowed, &environment, &accessor_traits, is_named)
            } else {
                borrowed.clone()
            };
            quote! {
                #[allow(unused_variables)]
                let #variable = #environment;
            }
        });
        quote!(#(#imports)* #variable #moves)
    };
    let expand_body = |block: &Block, usage, checks| {
        let body = expand_body(block, &result, &error, &owned, usage, bindings);
        let end = end_future(&quote!((#owned, #outcome)), checks);
        quote! {
            let #outcome: #result = #body;
            #[allow(unreachable_code)]
            #end
        }
    };
    let flow = contract.as_ref().map(|contract| &contract.flow);
    let slot = flow.map_or_else(|| quote!(_), |_| symbols::contract().into_token_stream());
    let body = if let Some(flow) = flow {
        let checked = expand_body(&block, Usage::Graded, Some(&flow.checks));
        let plain = flow.plain.as_ref();
        let plain = plain.map(|plain| expand_body(plain, Usage::Plain, None));
        flow.complete(&checked, plain)
    } else {
        expand_body(&block, Usage::Ungraded, None)
    };
    let future = quote!(move |#owned: #environment, #slot| async move { #body });
    let effect = create_effect(&future, contract.as_ref());

    Ok(quote! {
        #(#attrs)*
        #vis #sig {
            #effect
        }
    })
}

/// Creates an effect from the function that builds its `future`. With a contract, this function receives the slot
/// whose type is the grade in the signature.
fn create_effect(future: &TokenStream, contract: Option<&Contract>) -> TokenStream {
    let Some(Contract {
        constants, symbols, ..
    }) = contract
    else {
        return quote!(::efekt::__private::suspended(#future));
    };
    let constants = constants.iter().map(Constant::declaration);
    let function = if symbols.is_some() {
        quote!(depending)
    } else {
        quote!(graded)
    };
    quote! {
        #(#constants)*
        #symbols
        ::efekt::__private::#function(#future)
    }
}

/// Returns from a future. The `checks` come first, in a branch that never runs.
fn end_future(value: &TokenStream, checks: Option<&TokenStream>) -> TokenStream {
    if let Some(checks) = checks {
        quote!({
            if false {
                let _ = ::efekt::__private::impossible();
                #checks
            }
            return #value;
        })
    } else {
        quote!(return #value;)
    }
}

/// The effect that a function returns. Nothing looks into the type afterwards, so it is not parsed.
fn effect_type(
    environment: &Ident,
    output: &impl ToTokens,
    error: &impl ToTokens,
    contract: Option<&Contract>,
) -> ReturnType {
    let grade = contract.map(|Contract { grade, .. }| quote!(, Grade = #grade));
    let origin = contract.and_then(Contract::origin);
    let effect = quote! {
        ::efekt::Effect<
            impl ::efekt::Computation<
                #environment,
                Output = #output,
                Error = #error,
                Plan = impl ::core::marker::Sized
                #grade
            > #origin
        >
    };
    ReturnType::Type(
        Token![->](Span::call_site()),
        Box::new(Type::Verbatim(effect)),
    )
}

/// What a body is for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Usage {
    /// The function has no contract.
    Ungraded,
    /// The compiler compares the body with the contract. It also runs, unless there is another one.
    Graded,
    /// The body runs, and the compiler compares another one with the contract.
    Plain,
}

/// Expands a body into a block that produces the result, and borrows the environment from `owned`.
fn expand_body(
    block: &Block,
    result: &Type,
    error: &TokenStream,
    owned: &Ident,
    usage: Usage,
    bindings: impl Fn(&TokenStream) -> TokenStream,
) -> TokenStream {
    let is_graded = usage == Usage::Graded;
    let has_contract = usage != Usage::Ungraded;
    if let Some(Exits { label, mut body }) = Exits::find(block, result, error, has_contract) {
        let shared = quote_spanned!(owned.span()=> &#owned);
        perform::share_environment(&mut body, &shared, is_graded);
        let bindings = bindings(&shared);
        let label = label.map(|label| quote!(#label:));
        quote!({ #bindings #label { match () { () => #body } } })
    } else {
        let shared = names::variable("shared", Span::call_site()).into_token_stream();
        let mut block = block.clone();
        perform::share_environment(&mut block, &shared, is_graded);
        let bindings = bindings(&shared);
        let body = capture::isolate(&mut block, result);
        quote!({ let #shared = &#owned; async move { #bindings #body }.await })
    }
}

/// How often the effects of a function occur, and the proof of it.
struct Contract {
    /// The grade as a type, which callers see.
    grade: TokenStream,
    /// The types that stand for the lengths of slices, if the contract depends on any.
    symbols: Option<TokenStream>,
    constants: Vec<Constant>,
    flow: Flow,
}

impl Contract {
    /// Removes the contract from the attributes of a function, and prepares the body for it.
    fn take(
        attributes: &mut Vec<Attribute>,
        signature: &mut Signature,
        environment: &Ident,
        body: &mut Block,
    ) -> syn::Result<Option<Self>> {
        let Some(mut grade) = Grade::take_contract(attributes)? else {
            return Ok(None);
        };
        let constants = grade.constants();
        symbols::check_constants(&constants, signature)?;
        names::check_reserved(signature.to_token_stream())?;
        names::check_reserved(body.to_token_stream())?;
        let symbols = Symbols::of(signature, &grade)?;
        let flow = Flow::trace(signature, environment, body, &grade, symbols.as_ref())?;
        let (grade, symbols) = match symbols {
            Some(symbols) => (symbols.exported(&grade), Some(symbols.types(&flow.symbols))),
            None => (grade.into_token_stream(), None),
        };
        Ok(Some(Self {
            grade,
            symbols,
            constants,
            flow,
        }))
    }

    /// States that the contract is about the parameters of this function, if it depends on any.
    fn origin(&self) -> Option<TokenStream> {
        let is_symbolic = self.symbols.is_some();
        is_symbolic.then(|| quote!(+ ::efekt::__private::Checked))
    }
}

/// Wraps the environment, so that a graded function can use its services only by awaiting them.
///
/// The wrapper provides one service after the other. If the function names the type of its
/// environment, or requires no services, the wrapper also provides the environment to effects.
fn track(
    environment: &TokenStream,
    ty: &Ident,
    accessor_traits: &[Path],
    is_named: bool,
) -> TokenStream {
    let base = if is_named || accessor_traits.is_empty() {
        quote!(::efekt::Tracked::__new(#environment))
    } else {
        quote!(())
    };
    accessor_traits.iter().rfold(
        base,
        |rest, accessor_trait| quote!(<#ty as #accessor_trait>::__efekt_track(#environment, #rest)),
    )
}

fn check_signature(signature: &Signature) -> syn::Result<()> {
    let unsupported = |tokens: &dyn ToTokens, message| Err(Error::new_spanned(tokens, message));
    if let Some(constness) = &signature.constness {
        return unsupported(constness, "#[effect] does not support `const fn`");
    }
    if signature.asyncness.is_none() {
        return unsupported(&signature.fn_token, "#[effect] expects an `async fn`");
    }
    if let Some(abi) = &signature.abi {
        return unsupported(abi, "#[effect] does not support `extern` functions");
    }
    if let Some(receiver) = signature.receiver() {
        return unsupported(
            receiver,
            "#[effect] does not support methods with a receiver",
        );
    }
    Ok(())
}

fn mentions(tokens: TokenStream, name: &Ident) -> bool {
    tokens.into_iter().any(|token| match token {
        TokenTree::Group(group) => mentions(group.stream(), name),
        TokenTree::Ident(ident) => ident == *name,
        TokenTree::Punct(_) | TokenTree::Literal(_) => false,
    })
}

fn check_variable(variable: &Ident, signature: &mut Signature) -> syn::Result<()> {
    let mut conflict = Conflict {
        variable,
        error: None,
    };
    conflict.visit_signature_mut(signature);
    conflict.error.map_or(Ok(()), Err)
}

fn check_parameter(parameter: &Ident, signature: &Signature) -> syn::Result<()> {
    let mut declared = signature.generics.type_params();
    if declared.any(|declared| declared.ident == *parameter) {
        return Ok(());
    }
    let message = format!("`{parameter}` is not a type parameter of this function");
    Err(Error::new(parameter.span(), message))
}

/// Finds a function parameter that would hide the environment.
struct Conflict<'a> {
    variable: &'a Ident,
    error: Option<Error>,
}

impl VisitMut for Conflict<'_> {
    fn visit_pat_ident_mut(&mut self, pattern: &mut PatIdent) {
        if pattern.ident == *self.variable {
            let message = format!(
                "`{}` is also the name of the environment; choose another one with \
                 `#[effect(env = \"...\")]`",
                self.variable,
            );
            self.error = Some(Error::new(pattern.ident.span(), message));
        }
        visit_mut::visit_pat_ident_mut(self, pattern);
    }
}

/// The type that a function returns, and its parts.
struct Outcome {
    result: Type,
    output: TokenStream,
    error: TokenStream,
}

impl Outcome {
    fn parse(signature: &Signature) -> syn::Result<Self> {
        let expected = "an effectful function returns a `Result<A, E>`";
        let ReturnType::Type(_, declared) = &signature.output else {
            return Err(Error::new_spanned(&signature.ident, expected));
        };
        let mut declared = &**declared;
        while let Type::Group(group) = declared {
            declared = &group.elem;
        }
        let Type::Path(path) = declared else {
            return Err(Error::new_spanned(declared, expected));
        };

        if let Some(last) = path.path.segments.last()
            && last.ident == "Result"
            && let PathArguments::AngleBracketed(arguments) = &last.arguments
            && let [GenericArgument::Type(output), GenericArgument::Type(error)] =
                &*arguments.args.iter().collect::<Vec<_>>()
        {
            let mut result = declared.clone();
            capture::ElideImplTrait.visit_type_mut(&mut result);
            return Ok(Self {
                result,
                output: output.to_token_stream(),
                error: error.to_token_stream(),
            });
        }

        let output = quote!(<#declared as ::efekt::__private::Outcome>::Output);
        let error = quote!(<#declared as ::efekt::__private::Outcome>::Error);
        Ok(Self {
            result: parse_quote!(::core::result::Result<#output, #error>),
            output,
            error,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::environment::compact;

    fn message(options: TokenStream, item: TokenStream) -> String {
        match (Options::parse(options), syn::parse2(item)) {
            (Ok(options), Ok(function)) => expand_function(options, function).err(),
            (Err(error), _) | (_, Err(error)) => Some(error),
        }
        .expect("the macro should reject this")
        .to_string()
    }

    #[test]
    fn a_function_returns_an_effect_that_owns_its_arguments() {
        let actual = expand(
            TokenStream::new(),
            quote! {
                #[doc = "Loads a user."]
                #[inline]
                pub(crate) async fn load<'a, T, const N: usize>(
                    mut id: u64,
                    _: Guard,
                    #[cfg(test)] (a, b): Pair<'a, N>,
                ) -> Result<User<T>, LoadError>
                where
                    T: Copy,
                {
                    find(id).await
                }
            },
        );
        let expected = quote! {
            #[doc = "Loads a user."]
            #[inline]
            pub(crate) fn load<'a, T, const N: usize, __Env>(
                id: u64,
                __efekt_parameter1: Guard,
                #[cfg(test)] __efekt_parameter2: Pair<'a, N>,
            ) -> ::efekt::Effect<
                impl ::efekt::Computation<
                    __Env,
                    Output = User<T>,
                    Error = LoadError,
                    Plan = impl ::core::marker::Sized
                >
            >
            where
                T: Copy,
            {
                ::efekt::__private::suspended(move |__efekt_environment: __Env, _| async move {
                    let __efekt_result: Result<User<T>, LoadError> = {
                    let mut id = id;
                    let __efekt_parameter1 = __efekt_parameter1;
                    let _ = __efekt_parameter1;
                    #[cfg(test)]
                    let __efekt_parameter2 = __efekt_parameter2;
                    #[cfg(test)]
                    let (a, b) = __efekt_parameter2;
                    {
                        match () {
                            () => {
                                ::efekt::__private::Perform::perform(find(id), &__efekt_environment).await
                            }
                        }
                    }
                    };
                    #[allow(unreachable_code)]
                        return (__efekt_environment, __efekt_result);
                })
            }
        };

        assert_eq!(compact(actual), compact(expected));
    }

    #[test]
    fn a_function_can_name_its_environment() {
        let function = quote!(
            async fn count<T, R: Copy>() -> Result<u64, ()> {
                Ok(1)
            }
        );
        let named = compact(expand(quote!(env = "ctx"), function.clone()));
        let typed = compact(expand(quote!(env = "ctx: R"), function));

        assert!(named.contains("fncount<T,R:Copy,__Env>()"));
        assert!(named.contains("letctx=&__efekt_environment;"));
        assert!(typed.contains("fncount<T,R:Copy>()"));
        assert!(typed.contains("impl::efekt::Computation<R,"));
        assert!(typed.contains("|__efekt_environment:R,_|"));
        assert!(typed.contains("letctx=&__efekt_environment;"));
    }

    #[test]
    fn requirements_bound_the_environment() {
        let bounds = |options: TokenStream, function: TokenStream| {
            let function = compact(expand(options, function));
            let start = function.find("where").unwrap();
            let end = function.find("{::efekt::__private::suspended").unwrap();
            function[start..end].to_owned()
        };

        let generated = quote! {
            #[requires(Database, domain::Mailer)]
            async fn run<T>(value: T) -> Result<(), ()> where T: Copy { Ok(()) }
        };
        assert_eq!(
            bounds(TokenStream::new(), generated),
            "whereT:Copy,__Env:HasDatabase+domain::HasMailer",
        );

        let declared = quote! {
            #[requires(Database)]
            async fn run<R: Copy>() -> Result<(), ()> { Ok(()) }
        };
        assert_eq!(
            bounds(quote!(env = "env: R"), declared),
            "whereR:HasDatabase"
        );
    }

    #[test]
    fn the_body_can_call_the_methods_of_required_services() {
        let function = compact(expand(
            TokenStream::new(),
            quote! {
                #[requires(Database, domain::Mailer)]
                async fn run() -> Result<(), ()> { Ok(()) }
            },
        ));

        assert!(function.contains(
            "{#[allow(unused_imports)]useDatabaseas_;\
             #[allow(unused_imports)]usedomain::Maileras_;",
        ));
    }

    #[test]
    fn a_parameter_cannot_hide_an_environment_that_is_used() {
        let unused = quote!(
            async fn run(env: u64) -> Result<u64, ()> {
                Ok(env)
            }
        );
        assert!(expand_function(Options::default(), syn::parse2(unused.clone()).unwrap()).is_ok());

        let actual = message(TokenStream::new(), quote!(#[requires(Database)] #unused));
        assert!(actual.contains("`env` is also the name of the environment"));
    }

    #[test]
    fn the_output_and_the_error_come_from_the_return_type() {
        let outcome = |output: TokenStream| {
            let function: ItemFn = parse_quote!(async fn run() -> #output {});
            let outcome = Outcome::parse(&function.sig).unwrap();
            [outcome.output, outcome.error].map(compact)
        };

        for path in [
            quote!(Result),
            quote!(core::result::Result),
            quote!(::std::result::Result),
        ] {
            assert_eq!(outcome(quote!(#path<(A, B), E>)), ["(A,B)", "E"]);
        }
        for alias in [quote!(io::Result<A>), quote!(Outcome<A, E>), quote!(Done)] {
            let expected = ["Output", "Error"].map(|part| {
                let part = format_ident!("{part}");
                compact(quote!(<#alias as ::efekt::__private::Outcome>::#part))
            });
            assert_eq!(outcome(alias), expected);
        }
    }

    #[test]
    fn unsupported_functions_are_rejected() {
        let supported = quote!(
            async fn run(id: u64) -> Result<(), ()> {
                Ok(())
            }
        );

        for (item, expected) in [
            (
                quote!(
                    fn run() -> Result<(), ()> {}
                ),
                "an `async fn`",
            ),
            (
                quote!(
                    const async fn run() -> Result<(), ()> {}
                ),
                "`const fn`",
            ),
            (
                quote!(
                    async extern "C" fn run() -> Result<(), ()> {}
                ),
                "`extern`",
            ),
            (
                quote!(
                    async fn run(&self) -> Result<(), ()> {}
                ),
                "a receiver",
            ),
            (
                quote!(
                    async fn run() {}
                ),
                "returns a `Result<A, E>`",
            ),
            (
                quote!(
                    async fn run() -> (u8, u8) {}
                ),
                "returns a `Result<A, E>`",
            ),
            (
                quote!(
                    struct Run;
                ),
                "expected `fn`",
            ),
        ] {
            let actual = message(TokenStream::new(), item);
            assert!(actual.contains(expected), "{actual}");
        }
        for (options, expected) in [
            (quote!(send), "unsupported effect option"),
            (quote!(env), "expected `=`"),
            (quote!(env = ctx), "expected string literal"),
            (quote!(env = "1"), "`1` does not name an environment"),
            (quote!(env = "self"), "`self` does not name an environment"),
            (quote!(env = "a b"), "`a b` does not name an environment"),
            (quote!(env = "a", env = "b"), "more than once"),
            (quote!(env = "ctx: R"), "`R` is not a type parameter"),
            (
                quote!(env = "id"),
                "`id` is also the name of the environment",
            ),
        ] {
            let actual = message(options, supported.clone());
            assert!(actual.contains(expected), "{actual}");
        }
    }
}
