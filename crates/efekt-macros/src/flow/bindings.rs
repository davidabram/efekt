//! Follows stored results from the variable that holds them to the places that use it.
//!
//! A `Result` in a variable has the same outcome wherever the function inspects it, if nothing can
//! change the variable. So only variables that `let` introduces without `mut` count, and only if the
//! macro sees where their value comes from.
//!
//! What identifies a variable is the place where it is introduced, not its name. [`Bindings`] knows all
//! names that can be used at the current place. If another variable has the same name, a macro of the
//! user could still confuse the two, because names do not tell where they come from. Then every use
//! comes with evidence that does not compile if the name refers to another variable.

use std::collections::BTreeSet;

use proc_macro2::{Ident, Span, TokenStream};
use quote::{ToTokens, format_ident, quote, quote_spanned};
use syn::ext::IdentExt;
use syn::parse::{Parse, ParseStream};
use syn::spanned::Spanned;
use syn::visit_mut::{self, VisitMut};
use syn::{
    Attribute, Block, Expr, ExprPath, ExprReference, ExprUnary, FnArg, GenericParam, Item, Macro,
    Pat, PatGuard, PatIdent, Path, Result, Signature, Stmt, Token, UnOp, UseTree, parse_quote,
};

use super::attributes;
use super::slices::{Form, Measured, Size};
use super::steps::Uses;
use crate::{capture, names, symbols};

/// A variable that holds a result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stored {
    /// What identifies the result. Several variables can hold the same one.
    pub result: usize,
    /// Whether the variable holds a reference to the result.
    pub is_reference: bool,
    /// The number of the companion, if the name alone does not tell which variable it refers to.
    pub companion: Option<usize>,
    /// The statement that introduces the variable by a pattern, and can use it itself.
    pub origin: Option<Position>,
}

/// A statement, as the number of its block and its position there.
pub type Position = (usize, usize);

/// A name that can be used at the current place.
struct Name {
    /// Nothing if only the compiler knows the name, which can then be any.
    text: Option<String>,
    context: Option<String>,
    stored: Option<Stored>,
    /// The length if this is a slice, with a variable next to it that stands for the length.
    size: Option<(Size, Form)>,
}

/// The names that can be used at the current place, and what is known about the stored results.
#[derive(Default)]
pub struct Bindings {
    names: Vec<Name>,
    /// The number of variables so far that hold a result.
    count: usize,
    /// The results whose outcome matters anywhere. Others are not worth to be followed.
    pub relevant: BTreeSet<usize>,
    /// The results that should be in `relevant`.
    pub missed: BTreeSet<usize>,
    /// The results that should be in `relevant` if anything depends on them.
    pub considered: BTreeSet<usize>,
    /// Where the outcome of each result matters.
    pub uses: Uses,
    /// The number of uses so far.
    pub position: usize,
}

impl Bindings {
    /// Starts with the names that a function introduces itself.
    pub fn of(signature: &mut Signature, environment: &Ident, relevant: BTreeSet<usize>) -> Self {
        let mut bindings = Self {
            relevant,
            ..Self::default()
        };
        bindings.hide(Some(environment));
        for parameter in &signature.generics.params {
            if let GenericParam::Const(parameter) = parameter {
                bindings.hide(Some(&parameter.ident));
            }
        }
        for input in &mut signature.inputs {
            if let FnArg::Typed(input) = input {
                bindings.introduce(&mut input.pat, None);
            }
        }
        bindings
    }

    /// The number of names, which is what [`truncate`](Self::truncate) takes.
    pub fn len(&self) -> usize {
        self.names.len()
    }

    /// Forgets the names that have been added since a certain place.
    pub fn truncate(&mut self, length: usize) {
        self.names.truncate(length);
    }

    /// Returns a number for a new variable that holds a result.
    pub fn number(&mut self) -> usize {
        self.count += 1;
        self.count - 1
    }

    /// Adds a name that refers to something unknown.
    fn hide(&mut self, name: Option<&Ident>) {
        self.names.push(Name {
            text: name.map(|name| name.unraw().to_string()),
            context: name.and_then(context),
            stored: None,
            size: None,
        });
    }

    /// Adds the names of the items in a block, which exist in the whole block.
    pub fn enter(&mut self, block: &Block) {
        for statement in &block.stmts {
            let Stmt::Item(item) = statement else {
                continue;
            };
            if !attributes_of(item).is_some_and(|attributes| attributes.iter().all(is_inert)) {
                self.hide(None);
            }
            match item {
                Item::Const(item) => self.hide(Some(&item.ident)),
                Item::Enum(_)
                | Item::Impl(_)
                | Item::Macro(_)
                | Item::Mod(_)
                | Item::Trait(_)
                | Item::TraitAlias(_)
                | Item::Type(_)
                | Item::Union(_) => {}
                Item::Fn(item) => self.hide(Some(&item.sig.ident)),
                Item::Static(item) => self.hide(Some(&item.ident)),
                Item::Struct(item) => self.hide(Some(&item.ident)),
                Item::Use(item) => self.import(&item.tree),
                _ => self.hide(None),
            }
        }
    }

    fn import(&mut self, tree: &UseTree) {
        match tree {
            UseTree::Glob(_) => self.hide(None),
            UseTree::Group(group) => {
                for tree in &group.items {
                    self.import(tree);
                }
            }
            UseTree::Name(name) => self.hide(Some(&name.ident)),
            UseTree::Path(path) => self.import(&path.tree),
            UseTree::Rename(name) => self.hide(Some(&name.rename)),
        }
    }

    /// Whether something else could have this name.
    pub fn is_ambiguous(&self, name: &Ident) -> bool {
        let name = name.unraw().to_string();
        let mut names = self.names.iter();
        names.any(|other| other.text.as_ref().is_none_or(|other| *other == name))
    }

    /// Adds the variables of a pattern. If it is only a name, it can stand for a stored result.
    ///
    /// Returns whether it does.
    pub fn introduce(&mut self, pattern: &mut Pat, value: Option<Stored>) -> bool {
        let whole = whole_value(pattern).cloned();
        let stored = whole.filter(|name| value.is_some() && !self.is_ambiguous(name));
        self.visit_pat_mut(pattern);
        if let Some(name) = &stored {
            self.store(name, value);
        }
        stored.is_some()
    }

    /// Adds a variable that holds a result.
    pub fn store(&mut self, name: &Ident, stored: Option<Stored>) {
        self.hide(Some(name));
        if let Some(name) = self.names.last_mut() {
            name.stored = stored;
        }
    }

    /// Records that the last variable with this name is a slice whose length is known.
    pub fn measure(&mut self, name: &Ident, size: Size, form: Form) {
        let text = name.unraw().to_string();
        let mut names = self.names.iter_mut().rev();
        if let Some(name) = names.find(|other| other.text.as_ref() == Some(&text)) {
            name.size = Some((size, form));
        }
    }

    /// The length of the slice that an expression refers to, if it is known.
    ///
    /// The variable next to that of the slice is the proof that the name means the slice: it has the same
    /// origin.
    pub fn measured(&self, expression: &Expr) -> Option<Measured> {
        if !attributes(expression).is_empty() {
            return None;
        }
        match expression {
            Expr::Group(group) => self.measured(&group.expr),
            Expr::Paren(parentheses) => self.measured(&parentheses.expr),
            Expr::Path(path) => {
                let name = plain_name(path)?;
                let innermost = self.innermost(name)?;
                let (size, form) = innermost.size?;
                let is_same = innermost.context == context(name);
                is_same.then(|| Measured {
                    size,
                    form,
                    companion: Some(symbols::length(name)),
                })
            }
            _ => None,
        }
    }

    /// The name that a path refers to, as far as names tell.
    fn innermost(&self, name: &Ident) -> Option<&Name> {
        self.names.get(self.innermost_position(name)?)
    }

    fn innermost_position(&self, name: &Ident) -> Option<usize> {
        let text = name.unraw().to_string();
        let mut names = self.names.iter();
        names.rposition(|other| other.text.as_ref().is_none_or(|other| *other == text))
    }

    /// What identifies the variable that a name refers to, until another one with the same name hides it.
    pub fn position_of(&self, name: &Ident) -> Option<usize> {
        let position = self.innermost_position(name)?;
        let innermost = &self.names[position];
        let is_same = innermost.text.is_some() && innermost.context == context(name);
        is_same.then_some(position)
    }

    /// The stored result that an expression refers to.
    pub fn find(&self, expression: &Expr) -> Option<Stored> {
        if !attributes(expression).is_empty() {
            return None;
        }
        match expression {
            Expr::Group(group) => self.find(&group.expr),
            Expr::Paren(parentheses) => self.find(&parentheses.expr),
            Expr::Path(path) => {
                let name = plain_name(path)?;
                let innermost = self.innermost(name)?;
                innermost
                    .stored
                    .filter(|_| innermost.context == context(name))
            }
            Expr::Reference(ExprReference {
                mutability: None,
                expr,
                ..
            }) => {
                let stored = self.find(expr)?;
                (!stored.is_reference).then_some(Stored {
                    is_reference: true,
                    ..stored
                })
            }
            Expr::Unary(ExprUnary {
                op: UnOp::Deref(_),
                expr,
                ..
            }) => {
                let stored = self.find(expr)?;
                stored.is_reference.then_some(Stored {
                    is_reference: false,
                    ..stored
                })
            }
            _ => None,
        }
    }

    /// Records that the outcome of a result matters here, and returns the position of this use.
    ///
    /// Returns nothing if the result has not been followed, unless it is not certain yet that anything
    /// depends on it.
    pub fn inspect(&mut self, result: usize, is_tentative: bool) -> Option<usize> {
        if is_tentative {
            self.considered.insert(result);
        } else if !self.relevant.contains(&result) {
            self.missed.insert(result);
            return None;
        }
        self.position += 1;
        self.uses.entry(result).or_default().push(self.position);
        Some(self.position)
    }

    /// Records that nothing depends on the outcome at this position after all.
    pub fn disregard(&mut self, result: usize, position: usize) {
        if let Some(positions) = self.uses.get_mut(&result) {
            positions.retain(|other| *other != position);
        }
    }
}

impl VisitMut for Bindings {
    fn visit_pat_ident_mut(&mut self, pattern: &mut PatIdent) {
        self.hide(Some(&pattern.ident));
        visit_mut::visit_pat_ident_mut(self, pattern);
    }

    fn visit_pat_mut(&mut self, pattern: &mut Pat) {
        match pattern {
            Pat::Macro(_) | Pat::Verbatim(_) => self.hide(None),
            _ => visit_mut::visit_pat_mut(self, pattern),
        }
    }

    fn visit_expr_mut(&mut self, _: &mut Expr) {}
}

/// The attributes of an item that declares nothing but what it says.
fn attributes_of(item: &Item) -> Option<&[Attribute]> {
    Some(match item {
        Item::Const(item) => &item.attrs,
        Item::Enum(item) => &item.attrs,
        Item::Fn(item) => &item.attrs,
        Item::Impl(item) => &item.attrs,
        Item::Macro(item) if item.ident.is_some() => &item.attrs,
        Item::Mod(item) => &item.attrs,
        Item::Static(item) => &item.attrs,
        Item::Struct(item) => &item.attrs,
        Item::Trait(item) => &item.attrs,
        Item::Type(item) => &item.attrs,
        Item::Union(item) => &item.attrs,
        Item::Use(item) => &item.attrs,
        _ => return None,
    })
}

/// Whether an attribute certainly adds no other item next to its own one.
fn is_inert(attribute: &Attribute) -> bool {
    let names = [
        "allow",
        "cfg",
        "deny",
        "deprecated",
        "doc",
        "expect",
        "forbid",
        "inline",
        "must_use",
        "warn",
    ];
    names.iter().any(|name| capture::is_named(attribute, name))
}

/// A hint which macro has written a name, if any.
///
/// The compiler distinguishes names that look the same but come from different macros, and prints a
/// number for that before the position of a name. It does not promise to do so. Therefore this only
/// decides whether it is worth to follow a variable. The proof that a name refers to a certain variable
/// is always the companion of the variable.
fn context(name: &Ident) -> Option<String> {
    let span = format!("{:?}", name.span());
    let number = span.strip_prefix('#')?.split(' ').next()?;
    Some(number.to_owned())
}

/// The name that a pattern gives to the whole value, if nothing can change the variable.
fn whole_value(pattern: &Pat) -> Option<&Ident> {
    match pattern {
        Pat::Guard(PatGuard { pat, .. }) => whole_value(pat),
        Pat::Ident(PatIdent {
            by_ref: None,
            mutability: None,
            ident,
            ..
        }) => Some(ident),
        Pat::Paren(pattern) => whole_value(&pattern.pat),
        _ => None,
    }
}

/// The only name in the pattern of a `let`, if nothing can change the variable.
pub fn variable_of(pattern: &Pat) -> Option<&Ident> {
    match pattern {
        Pat::Ident(PatIdent {
            by_ref: None,
            mutability: None,
            subpat: None,
            ident,
            ..
        }) => Some(ident),
        Pat::Paren(pattern) => variable_of(&pattern.pat),
        Pat::Type(pattern) => variable_of(&pattern.pat),
        _ => None,
    }
}

/// The same for a variable that certainly has the type of the slice that it is assigned.
///
/// Another type could be one to which the compiler converts a slice, with methods of its own.
pub fn slice_of(pattern: &Pat) -> Option<&Ident> {
    match pattern {
        Pat::Paren(pattern) => slice_of(&pattern.pat),
        Pat::Type(typed) if !symbols::is_slice(&typed.ty) => None,
        _ => variable_of(pattern),
    }
}

/// Whether the pattern of a `let` states a type.
pub fn is_typed(pattern: &Pat) -> bool {
    match pattern {
        Pat::Paren(pattern) => is_typed(&pattern.pat),
        _ => matches!(pattern, Pat::Type(_)),
    }
}

/// The name in a path that can be a variable.
fn plain_name(path: &ExprPath) -> Option<&Ident> {
    let ExprPath {
        attrs,
        qself: None,
        path,
    } = path
    else {
        return None;
    };
    path.get_ident().filter(|_| attrs.is_empty())
}

/// The name of the variable in an expression for which [`Bindings::find`] returns something.
fn name_of(expression: &Expr) -> Option<&Ident> {
    match expression {
        Expr::Group(group) => name_of(&group.expr),
        Expr::Paren(parentheses) => name_of(&parentheses.expr),
        Expr::Path(path) => plain_name(path),
        Expr::Reference(reference) => name_of(&reference.expr),
        Expr::Unary(operation) => name_of(&operation.expr),
        _ => None,
    }
}

/// The name of the companion of a variable, which has the same scope.
fn companion_of(name: &Ident) -> Ident {
    let span = Span::call_site().resolved_at(name.span());
    format_ident!("__efekt_companion_{}", name.unraw(), span = span)
}

/// Introduces the companion of a variable.
pub fn companion(name: &Ident, number: usize) -> Stmt {
    let companion = companion_of(name);
    parse_quote! {
        #[allow(clippy::all, clippy::pedantic, clippy::restriction, unused)]
        let #companion = ::efekt::__private::Companion::<#number>;
    }
}

/// Gives a slice another name, together with the variable for its length.
pub fn alias(name: &Ident, length: &Expr) -> Stmt {
    let name = symbols::length(name);
    parse_quote! {
        #[allow(clippy::all, clippy::pedantic, clippy::restriction, unused)]
        let #name = #length;
    }
}

/// The arguments of `matches!`.
pub struct Matches {
    pub value: Expr,
    pub pattern: Pat,
}

impl Parse for Matches {
    fn parse(input: ParseStream) -> Result<Self> {
        let value = input.parse()?;
        input.parse::<Token![,]>()?;
        let pattern = Pat::parse_multi_with_leading_vert(input)?;
        input.parse::<Option<Token![,]>>()?;
        if input.is_empty() {
            Ok(Self { value, pattern })
        } else {
            Err(input.error("a guard can do anything"))
        }
    }
}

impl Matches {
    /// The arguments, if this seems to be the macro of the standard library.
    pub fn of(invocation: &Macro) -> Option<Self> {
        let segments = &invocation.path.segments;
        let is_standard = segments.last()?.ident == "matches"
            && match segments.len() {
                1 => invocation.path.leading_colon.is_none(),
                2 => segments[0].ident == "core" || segments[0].ident == "std",
                _ => false,
            };
        let arguments = is_standard.then(|| invocation.parse_body());
        arguments?.ok()
    }
}

/// Requires that a macro is the one of the standard library.
///
/// If a name refers both to something that a block imports with `*` and to something else around the
/// block, it is ambiguous, which the compiler reports.
pub fn is_standard(path: &Path) -> TokenStream {
    let test = |name: &TokenStream| {
        quote! {{
            use ::efekt::__private::standard::*;
            let _ = #name!(0, _);
        }}
    };
    if path.segments.len() == 1 {
        return test(&path.to_token_stream());
    }
    let name = quote_spanned!(path.span()=> __efekt_matches);
    let test = test(&name);
    quote! {
        use #path as #name;
        #test
    }
}

/// What a use of a variable relies on.
#[derive(Clone, Copy)]
pub enum Reliance<'a> {
    /// The variable is the right one.
    Name,
    /// Its outcome cannot change. A pattern matches a reference as well as the value itself.
    Pattern,
    /// This method belongs to `Result`, and borrows the value.
    Borrowed(&'a Ident),
    /// The value itself is a `Result`, whose methods that take it come before all others.
    Value,
}

/// Requires what a use of a variable relies on, as statements that never run.
pub fn evidence(expression: &Expr, stored: Stored, reliance: Reliance) -> TokenStream {
    let ty = names::variable("type", Span::call_site());
    let method = names::variable("method", Span::call_site());
    let companion = stored.companion.zip(name_of(expression));
    let companion = companion.map(|(number, name)| {
        let companion = companion_of(name);
        quote_spanned!(name.span()=> ::efekt::__private::is_companion::<#number, _>(&#companion);)
    });
    let requires = |function: &str| {
        let function = Ident::new(function, Span::call_site());
        quote! {
            let #ty = ::efekt::__private::type_of(&#expression);
            ::efekt::__private::#function(&#ty);
        }
    };
    let others = match reliance {
        Reliance::Name => TokenStream::new(),
        Reliance::Pattern => requires("is_stored"),
        Reliance::Value => requires("is_result"),
        Reliance::Borrowed(_) if stored.is_reference => requires("is_reference"),
        Reliance::Borrowed(name) => {
            let value = requires("is_result");
            quote! {
                #value
                let #method = {
                    use ::efekt::__private::Methods as _;
                    ::efekt::__private::like(&#expression).#name()
                };
                ::efekt::__private::is_inherent(&#method);
            }
        }
    };
    quote!(#companion #others)
}
