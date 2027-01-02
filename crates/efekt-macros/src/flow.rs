//! Follows the control flow of a graded function.
//!
//! A macro sees which operations a function awaits and in which order, but not what they do. The types
//! of the operations tell that, and only the compiler knows them. So this module records the type of
//! each operation in a slot, and describes the control flow as calls of the functions in
//! `efekt::__private`. The compiler evaluates them when it checks their types.
//!
//! Everything that this module cannot follow is an error. Nothing counts as free of effects because
//! it is not understood.
//!
//! [`Tracer`] is the only place that knows which expressions change the control flow, and in which
//! order the parts of an expression are evaluated. It turns a body into [`Steps`], which then turn
//! into calls. [`Expressions`] finds all expressions without that knowledge, so that an expression
//! that the tracer overlooks is an error as well.

mod adapters;
mod bindings;
mod cases;
mod description;
mod iterations;
mod joins;
mod outcomes;
mod patterns;
mod situation;
mod slices;
mod slots;
mod steps;

use std::collections::BTreeSet;

use proc_macro2::{Delimiter, Literal, Span, TokenStream, TokenTree};
use quote::{ToTokens, quote, quote_spanned};
use syn::ext::IdentExt;
use syn::punctuated::Punctuated;
use syn::token::{Brace, Paren};
use syn::visit_mut::{self, VisitMut};
use syn::{
    AngleBracketedGenericArguments, Arm, Attribute, BinOp, Block, Error, Expr, ExprAssign,
    ExprAwait, ExprBinary, ExprBlock, ExprCall, ExprConst, ExprForLoop, ExprGroup, ExprIf, ExprLet,
    ExprLit, ExprMatch, ExprParen, ExprPath, ExprUnary, GenericArgument, Ident, Item, Lifetime,
    Lit, Local, LocalInit, Macro, Pat, PatGuard, Path, PathArguments, PathSegment, Safety,
    Signature, Stmt, StmtMacro, Token, Type, UnOp, parse_quote, parse_quote_spanned,
};

use self::adapters::{Chain, Window};
use self::bindings::{Bindings, Companion, Confirmation, Fact, Position, Reliance, Stored};
use self::iterations::Variables;
use self::outcomes::{Proofs, Sink};
use self::patterns::Matched;
pub use self::slices::Form;
use self::slices::{Measured, Named, Operand, Size, Slices};
use self::slots::Slot;
use self::steps::{Branch, Condition, Ending, Head, Jump, Kind, Loop, Step, Steps};
use crate::grade::Grade;
use crate::symbols::{self, Symbols};
use crate::{capture, invocation, names, tokens};

/// What the generated code needs in addition to the body.
pub struct Flow {
    /// The body without anything that helps to describe it, if the other one must not run.
    pub plain: Option<Block>,
    /// The declarations of the slots, which the borrow checker has to see.
    pub slots: TokenStream,
    /// The statements that describe the control flow.
    pub checks: TokenStream,
    /// The names of types that stand for lengths in these statements.
    pub symbols: BTreeSet<Ident>,
}

impl Flow {
    /// Lets a body record its operations, and describes when it performs them.
    ///
    /// `symbols` are the slices whose lengths the contract can depend on, if it depends on any.
    pub fn trace(
        signature: &mut Signature,
        environment: &Ident,
        body: &mut Block,
        contract: &Grade,
        symbols: Option<&Symbols>,
    ) -> syn::Result<Self> {
        Parenthesize.visit_block_mut(body);
        let expected = Expressions::count(body);
        let original = body.clone();
        let mut relevant = BTreeSet::new();
        let mut interest = if contract.is_by_outcome() {
            Interest::Contract
        } else {
            Interest::Unknown
        };
        let mentioned = symbols.map_or_default(|symbols| symbols.mentioned(contract));
        let mut is_divided = false;
        let tracer = loop {
            let mut tracer = Tracer {
                variables: Variables::of(signature, body, environment),
                bindings: Bindings::of(signature, environment, relevant),
                is_unsafe: matches!(signature.safety, Safety::Unsafe(_)),
                interest,
                only_upper_bounds: contract.only_upper_bounds(),
                constants: if contract.follows_constants() {
                    Constants::Followed
                } else {
                    Constants::Unknown
                },
                slices: Slices {
                    mentioned: mentioned.clone(),
                    is_divided,
                    ..Slices::default()
                },
                ..Tracer::default()
            };
            let names = symbols.into_iter().flat_map(Symbols::forms);
            for (slice, (name, form)) in names.enumerate() {
                let size = Size::Slice { slice, skipped: 0 };
                tracer.bindings.learn(name, Fact::List(size, form));
            }
            tracer.function(body);
            let is_decisive = tracer.is_decisive && interest == Interest::Unknown;
            let has_cases = tracer.slices.needs_cases || !cases::cuts(&tracer.steps).is_empty();
            let is_incomplete = has_cases && !is_divided;
            if tracer.bindings.missed.is_empty() && !is_decisive && !is_incomplete {
                break tracer;
            }
            is_divided |= has_cases;
            body.clone_from(&original);
            relevant = tracer.bindings.relevant;
            relevant.append(&mut tracer.bindings.missed);
            if is_decisive {
                interest = Interest::Decisions;
                relevant.append(&mut tracer.bindings.considered);
            }
        };
        match tracer.error {
            Some(error) => Err(error),
            None if tracer.expressions != expected => {
                let message =
                    "this function contains an expression whose effects cannot be tracked";
                Err(Error::new(Span::call_site(), message))
            }
            None => {
                let divided = symbols.filter(|_| is_divided);
                let description = description::describe(&tracer, contract, divided);
                let slots = &tracer.slots;
                let plain = (tracer.purpose == Purpose::Check).then_some(original);
                let flow = slots::declare(contract, symbols, slots, description, is_divided);
                Ok(Self { plain, ..flow })
            }
        }
    }
}

impl Flow {
    /// Connects the body that has been described with its slots. If there is a `plain` one, only that one runs.
    ///
    /// The other one is then in a future that is never created, so it does not take part in the size of this one.
    /// The borrow checker still sees both.
    pub fn complete(&self, checked: &TokenStream, plain: Option<TokenStream>) -> TokenStream {
        let slots = &self.slots;
        let Some(plain) = plain else {
            return quote!(#slots #checked);
        };
        quote! {
            #[allow(clippy::all, clippy::pedantic, clippy::restriction, unused)]
            if false {
                let _ = async move { #slots #checked };
                loop {}
            }
            #plain
        }
    }
}

/// The code that a message of the compiler refers to.
#[derive(Clone, Copy)]
struct Place {
    first: Span,
    last: Span,
}

impl Place {
    fn at(span: Span) -> Self {
        Self {
            first: span,
            last: span,
        }
    }

    fn of(tokens: &impl ToTokens) -> Self {
        let mut spans = tokens.to_token_stream().into_iter().map(|token| {
            let TokenTree::Group(group) = &token else {
                return (token.span(), token.span());
            };
            (group.span_open(), group.span_close())
        });
        let Some((first, last)) = spans.next() else {
            return Self::at(Span::call_site());
        };
        let last = spans.last().map_or(last, |(_, last)| last);
        Self { first, last }
    }

    /// Calls one of the functions in `efekt::__private` with a state, numbers of iterations and a slot.
    ///
    /// If the call does not compile, the message refers to this place, as if the user had written
    /// the call there. For that, the arguments need spans without hygiene, which the variables do not have.
    /// An expression for the field of a variable has the span of its first and last token.
    fn call(
        self,
        function: &str,
        state: &Ident,
        counts: Option<&TokenStream>,
        slot: Option<&TokenStream>,
    ) -> TokenStream {
        let located = |variable: Vec<TokenTree>| {
            let mut field = Literal::u8_unsuffixed(0);
            field.set_span(self.last);
            [
                tokens::group(Delimiter::Parenthesis, variable, self.first),
                tokens::punct('.', self.first),
                field.into(),
            ]
        };
        let mut arguments = Vec::from(located(vec![state.clone().into()]));
        if let Some(counts) = counts {
            arguments.push(tokens::punct(',', self.last));
            arguments.extend(counts.clone());
        }
        if let Some(slot) = slot {
            arguments.push(tokens::punct(',', self.last));
            arguments.extend(located(slot.clone().into_iter().collect()));
        }
        let mut call = Vec::new();
        tokens::path(&mut call, &["efekt"], self.first);
        tokens::path(&mut call, &["__private", function], self.last);
        call.push(tokens::group(Delimiter::Parenthesis, arguments, self.last));
        call.into_iter().collect()
    }
}

/// Calls a function of `efekt::__private` with syntax trees as the arguments.
///
/// Everything is built by hand, because parsing generated code would take most of the time of this macro. An
/// [`Expr::Verbatim`] would be simpler, but stands for syntax that is unknown to this crate. The function would
/// then need a future within its future.
pub fn generated_call(
    function: &str,
    generics: Option<TokenStream>,
    arguments: impl IntoIterator<Item = Expr>,
    span: Span,
) -> Expr {
    let mut args = Punctuated::new();
    for argument in arguments {
        if !args.is_empty() {
            args.push_punct(Token![,](span));
        }
        args.push_value(without_parentheses(argument));
    }
    Expr::Call(ExprCall {
        attrs: Vec::new(),
        func: Box::new(named(private(function, generics, span))),
        paren_token: Paren(span),
        args,
    })
}

/// The expression as an argument of a function, for which the compiler would call parentheses unnecessary.
pub fn without_parentheses(expression: Expr) -> Expr {
    match expression {
        Expr::Paren(ExprParen { attrs, expr, .. }) if attrs.is_empty() => {
            without_parentheses(*expr)
        }
        _ => expression,
    }
}

/// The path of something in `efekt::__private`, with these generic arguments.
pub fn private(name: &str, generics: Option<TokenStream>, span: Span) -> Path {
    let names = ["efekt", "__private", name];
    let mut segments = Punctuated::new();
    for name in names {
        if !segments.is_empty() {
            segments.push_punct(Token![::](span));
        }
        segments.push_value(PathSegment::from(Ident::new(name, span)));
    }
    if let (Some(generics), Some(last)) = (generics, segments.last_mut()) {
        let generics = GenericArgument::Type(Type::Verbatim(generics));
        last.arguments = PathArguments::AngleBracketed(AngleBracketedGenericArguments {
            colon2_token: Some(Token![::](span)),
            lt_token: Token![<](span),
            args: Punctuated::from_iter([generics]),
            gt_token: Token![>](span),
        });
    }
    Path {
        leading_colon: Some(Token![::](span)),
        segments,
    }
}

/// An expression that refers to a variable or an item.
pub fn named(path: impl Into<Path>) -> Expr {
    Expr::Path(ExprPath {
        attrs: Vec::new(),
        qself: None,
        path: path.into(),
    })
}

/// A function whose type is also that of a variable.
///
/// Naming the function twice would not do, because the arguments can decide about its generic arguments.
fn remembered(function: Expr, variable: &Ident, span: Span) -> Expr {
    let assignment = Expr::Assign(ExprAssign {
        attrs: Vec::new(),
        left: Box::new(named(variable.clone())),
        eq_token: Token![=](span),
        right: Box::new(function),
    });
    Expr::Block(ExprBlock {
        attrs: Vec::new(),
        label: None,
        block: Block {
            brace_token: Brace(span),
            stmts: vec![
                Stmt::Expr(assignment, Some(Token![;](span))),
                Stmt::Expr(named(variable.clone()), None),
            ],
        },
    })
}

/// A statement of generated code, which nothing has to look into.
fn generated_statement(tokens: TokenStream) -> Stmt {
    Stmt::Item(Item::Verbatim(tokens))
}

/// The place where a body ends: its last expression, or its closing brace.
fn end_of(body: &Block) -> Place {
    match body.stmts.last() {
        Some(Stmt::Expr(last, None)) => match last {
            Expr::Block(_) | Expr::If(_) | Expr::Match(_) | Expr::Unsafe(_) => {
                Place::at(Place::of(last).last)
            }
            _ => Place::of(last),
        },
        _ => Place::at(body.brace_token.span.close()),
    }
}

/// Counts the expressions that a function evaluates.
///
/// Closures and `async` blocks are not evaluated where they appear, and constants not at all.
struct Expressions(usize);

impl Expressions {
    fn count(body: &mut Block) -> usize {
        let mut expressions = Self(0);
        expressions.visit_block_mut(body);
        expressions.0
    }
}

impl VisitMut for Expressions {
    fn visit_expr_mut(&mut self, expression: &mut Expr) {
        self.0 += 1;
        match expression {
            Expr::Async(_) | Expr::Closure(_) => {}
            Expr::Repeat(repetition) => self.visit_expr_mut(&mut repetition.expr),
            _ => visit_mut::visit_expr_mut(self, expression),
        }
    }

    fn visit_angle_bracketed_generic_arguments_mut(
        &mut self,
        _: &mut AngleBracketedGenericArguments,
    ) {
    }

    fn visit_attribute_mut(&mut self, _: &mut Attribute) {}

    fn visit_expr_const_mut(&mut self, _: &mut ExprConst) {}

    fn visit_item_mut(&mut self, _: &mut Item) {}

    fn visit_pat_mut(&mut self, pattern: &mut Pat) {
        if !matches!(pattern, Pat::Range(_)) {
            visit_mut::visit_pat_mut(self, pattern);
        }
    }

    fn visit_type_mut(&mut self, _: &mut Type) {}
}

/// Puts the fragments of macros into parentheses.
///
/// If a macro inserts `a || b` for `$left` into `$left == c`, it means `(a || b) == c`, and this is
/// what [`Tracer`] describes. The compiler however forgets the limits of a fragment when it parses
/// the result of another macro, and would evaluate `a || (b == c)`.
struct Parenthesize;

impl VisitMut for Parenthesize {
    fn visit_expr_mut(&mut self, expression: &mut Expr) {
        visit_mut::visit_expr_mut(self, expression);
        if let Expr::Group(group) = expression
            && !has_limits(&group.expr)
        {
            let ExprGroup {
                attrs,
                group_token,
                expr,
            } = group;
            let span = Span::call_site().located_at(group_token.span);
            let mut parentheses: ExprParen = parse_quote_spanned!(span=> (#expr));
            parentheses.attrs = std::mem::take(attrs);
            *expression = Expr::Paren(parentheses);
        }
    }

    fn visit_item_mut(&mut self, _: &mut Item) {}
}

/// Whether an expression remains the same wherever it is inserted.
fn has_limits(expression: &Expr) -> bool {
    matches!(
        expression,
        Expr::Array(_) | Expr::Lit(_) | Expr::Paren(_) | Expr::Path(_) | Expr::Tuple(_)
    )
}

/// A loop or a block that a jump can lead to.
struct Scope {
    /// Identifies the scope within the function.
    number: usize,
    label: Option<Ident>,
    is_loop: bool,
}

/// How deeply compound assignments whose order matters can be nested in each other.
///
/// Each of them is described in both orders, so the description doubles with each level.
const ORDERS: usize = 3;

/// Whether the compiler evaluates the constants in `take` and `skip`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Constants {
    Followed,
    #[default]
    Unknown,
}

/// Why a description follows the outcomes of operations.
///
/// A contract for each outcome always needs that. For others, the first description leaves out the
/// proofs, and only finds out whether an outcome decides about anything.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Interest {
    /// Nobody knows yet whether anything depends on them.
    #[default]
    Unknown,
    /// They decide what the function does. The contract is the same for both.
    Decisions,
    /// The contract is different for them.
    Contract,
}

/// What the described body is for.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Purpose {
    #[default]
    Run,
    /// The compiler only checks it, because it could do something else than the one that the user wrote.
    Check,
}

#[derive(Default)]
struct Tracer {
    slots: Vec<Slot>,
    /// What happens in the current part of the function.
    steps: Steps,
    /// The `#[cfg]` attributes that apply to the current expression.
    conditions: Vec<Attribute>,
    /// The number of `conditions` that already apply to the current part.
    inherited: usize,
    /// The loops and blocks around the current expression.
    scopes: Vec<Scope>,
    /// The number of scopes so far.
    scope_count: usize,
    variables: Variables,
    bindings: Bindings,
    /// The results that the current block has stored.
    stored: Vec<usize>,
    /// The block and the statement in it that is described.
    position: Position,
    /// The number of blocks so far.
    blocks: usize,
    /// Statements that belong before others in the current block.
    insertions: Vec<(usize, Stmt)>,
    /// What the names in the current block have to refer to.
    proofs: Proofs,
    interest: Interest,
    /// Whether fewer effects never violate the contract.
    only_upper_bounds: bool,
    constants: Constants,
    /// Whether an outcome decides about anything. Without proofs, the description is not valid then.
    is_decisive: bool,
    is_unsafe: bool,
    /// The number of expressions that have been described.
    expressions: usize,
    slices: Slices,
    /// The number of operations so far.
    awaits: usize,
    purpose: Purpose,
    /// What the compiler has to confirm in front of the current statement.
    confirmations: Vec<Confirmation>,
    error: Option<Error>,
}

impl Tracer {
    /// Describes the body of a function.
    ///
    /// A result in a variable is worth to be followed only if its outcome matters later, which nobody
    /// knows where it is stored. So the function is described again if it turns out to matter.
    fn function(&mut self, body: &mut Block) {
        let end = end_of(body);
        if self.is_refined() {
            self.tail(body, Sink::Return);
        } else {
            self.block(body);
        }
        self.push(Kind::CanEnd(Ending::Either, end));
    }

    fn report(&mut self, error: Error) {
        match &mut self.error {
            Some(errors) => errors.combine(error),
            none => *none = Some(error),
        }
    }

    fn unsupported(&mut self, tokens: &impl ToTokens, message: &str) {
        self.report(Error::new_spanned(tokens, message));
    }

    fn push(&mut self, kind: Kind) {
        let conditions = self.conditions[self.inherited..].to_vec();
        self.steps.push(Step { conditions, kind });
    }

    /// Returns the steps of a part instead of adding them to the current one.
    fn part(&mut self, describe: impl FnOnce(&mut Self)) -> Steps {
        let outer = std::mem::take(&mut self.steps);
        let inherited = std::mem::replace(&mut self.inherited, self.conditions.len());
        describe(self);
        self.inherited = inherited;
        std::mem::replace(&mut self.steps, outer)
    }

    /// Adds the steps of a part to the current one, where more conditions can apply to them.
    fn append(&mut self, steps: Steps) {
        for Step { conditions, kind } in steps {
            self.with_conditions(&conditions, |tracer| tracer.push(kind));
        }
    }

    /// Returns the steps of a part that a jump can lead to, and the number of its scope.
    fn scope(
        &mut self,
        label: Option<&syn::Label>,
        is_loop: bool,
        describe: impl FnOnce(&mut Self),
    ) -> (usize, Steps) {
        let number = self.scope_count;
        self.scope_count += 1;
        self.scopes.push(Scope {
            number,
            label: label.map(|label| label.name.ident.unraw()),
            is_loop,
        });
        let steps = self.part(describe);
        self.scopes.pop();
        (number, steps)
    }

    /// Describes something that not every compilation contains, if the attributes say so.
    ///
    /// Each step gets the conditions. If it depends on an outcome, all of them become a single one.
    /// Otherwise, no step could rely on what another one has found out.
    fn conditional(&mut self, attributes: &[Attribute], describe: impl FnOnce(&mut Self)) {
        if !attributes.iter().any(capture::is_condition) {
            describe(self);
            return;
        }
        self.with_conditions(attributes, |tracer| {
            let uses = tracer.bindings.position;
            let steps = tracer.part(describe);
            if steps.len() > 1 && tracer.bindings.position > uses {
                let conditions = Vec::new();
                tracer.push(Kind::Either(vec![Branch { conditions, steps }]));
            } else {
                tracer.append(steps);
            }
        });
    }

    fn with_conditions<'a>(
        &mut self,
        attributes: impl IntoIterator<Item = &'a Attribute>,
        describe: impl FnOnce(&mut Self),
    ) {
        let length = self.conditions.len();
        let conditions = attributes
            .into_iter()
            .filter(|attribute| capture::is_condition(attribute));
        self.conditions.extend(conditions.cloned());
        describe(self);
        self.conditions.truncate(length);
    }

    fn slot(&mut self, is_operation: bool) -> Ident {
        let name = names::variable(&format!("slot{}", self.slots.len()), Span::call_site());
        self.slots.push(Slot {
            name: name.clone(),
            conditions: self.conditions.clone(),
            is_operation,
        });
        name
    }

    fn block(&mut self, block: &mut Block) {
        self.block_with(Vec::new(), block);
    }

    /// Describes a block that only runs if a pattern has given names to these slices.
    fn block_with(&mut self, named: Vec<Named>, block: &mut Block) {
        self.within_block(block, |tracer, statements| {
            tracer.measure_block(named);
            tracer.statements(statements, true);
        });
    }

    /// Introduces the variables for the lengths of these slices at the beginning of the current block.
    fn measure_block(&mut self, named: Vec<Named>) {
        let lengths = self.measure(named).into_iter();
        self.insertions.extend(lengths.map(|length| (0, length)));
    }

    /// Describes a block, and proves there what the description relies on.
    fn within_block(&mut self, block: &mut Block, describe: impl FnOnce(&mut Self, &mut [Stmt])) {
        let outer = (
            std::mem::take(&mut self.proofs),
            std::mem::take(&mut self.insertions),
            std::mem::take(&mut self.stored),
            self.position,
        );
        self.blocks += 1;
        self.position = (self.blocks, 0);
        let names = self.bindings.len();
        if block.stmts.iter().any(can_declare) {
            let informed = self.bindings.informed();
            self.proofs.prove(&self.conditions, &informed);
        }
        self.bindings.enter(block);
        describe(self, &mut block.stmts);
        self.confirm_names();
        self.bindings.truncate(names);
        if !self.stored.is_empty() {
            let stored = std::mem::take(&mut self.stored);
            self.push(Kind::Forget(stored));
        }
        for (index, statement) in self.insertions.drain(..).rev() {
            block.stmts.insert(index, statement);
        }
        let proofs;
        (proofs, self.insertions, self.stored, self.position) = outer;
        std::mem::replace(&mut self.proofs, proofs).insert(block);
    }

    /// Describes statements, which are the last ones of their block if `has_end` is set.
    fn statements(&mut self, statements: &mut [Stmt], has_end: bool) {
        let last = statements.len().saturating_sub(1);
        for (index, statement) in statements.iter_mut().enumerate() {
            self.position.1 = index;
            self.statement(statement, has_end && index == last);
            self.confirm_names();
        }
        self.position.1 = statements.len();
    }

    fn statement(&mut self, statement: &mut Stmt, is_last: bool) {
        match statement {
            Stmt::Local(local) => {
                let attributes = local.attrs.clone();
                self.conditional(&attributes, |tracer| tracer.local(local));
            }
            Stmt::Expr(expression, _) => self.expression(expression),
            Stmt::Macro(StmtMacro {
                attrs,
                mac,
                semi_token,
            }) => {
                let is_value = is_last && semi_token.is_none();
                if !is_value && !invocation::is_diverging(&mac.path) {
                    self.with_conditions(&*attrs, |tracer| tracer.confine(mac, *semi_token));
                    return;
                }
                let mut contained = None;
                self.with_conditions(&*attrs, |tracer| contained = Some(tracer.contain(mac)));
                let semicolon = (!is_value).then(|| semi_token.unwrap_or_default());
                let expression = parse_quote!(#(#attrs)* { #contained });
                *statement = Stmt::Expr(expression, semicolon);
            }
            Stmt::Item(_) => {}
        }
    }

    fn local(&mut self, local: &mut Local) {
        let Local {
            attrs, pat, init, ..
        } = local;
        let is_certain = !attrs.iter().any(capture::is_condition);
        if let Some(LocalInit {
            expr,
            diverge: None,
            ..
        }) = init
            && let Some(name) = bindings::variable_of(pat).cloned()
        {
            if let Some(stored) = self.store(expr) {
                self.name(&name, stored);
                return;
            }
            if is_certain && let Some((fact, source)) = self.fact(pat, expr) {
                self.bindings.store(&name, None);
                let alias = self.learn(&name, fact, source);
                self.insertions.push((self.position.1 + 1, alias));
                return;
            }
        }
        let mut parts = Vec::new();
        if let Some(LocalInit { expr, diverge, .. }) = init {
            if is_certain {
                parts = self.parts(pat, expr);
            }
            let condition = match diverge {
                Some(_) => self.match_outcome(pat, expr),
                None => None,
            };
            if let Some(condition) = condition.or_else(|| self.match_length(pat, expr)) {
                let alternative = self.part(|tracer| {
                    if let Some((_, alternative)) = diverge {
                        tracer.expression(alternative);
                    }
                    tracer.push(Kind::Diverge);
                });
                self.rest_on(&condition);
                self.push(Kind::If(condition, Steps::new(), alternative));
                self.introduce_parts(pat, parts);
                return;
            }
            self.expression(expr);
            if let Some((_, alternative)) = diverge {
                self.aside(|tracer| tracer.expression(alternative));
            }
        }
        self.pattern(pat);
        self.introduce_parts(pat, parts);
    }

    /// Describes the value of a variable if it says something about a length. The name is that of the variable next
    /// to one with the same length.
    ///
    /// Returns nothing without describing anything if it does not.
    fn fact(&mut self, pattern: &Pat, value: &mut Expr) -> Option<(Fact, Option<Companion>)> {
        if let Some(list) = self.measured(value) {
            bindings::slice_of(pattern)?;
            self.expression(value);
            let form = if bindings::is_typed(pattern) {
                Form::Slice
            } else {
                list.form
            };
            return Some((Fact::List(list.size, form), list.companion));
        }
        let length = Operand::of(value).and_then(|operand| self.operand(operand));
        if let Some(length) = length.filter(|length| self.is_mentioned(length)) {
            self.expression(value);
            return Some((Fact::Length(length.size), length.companion));
        }
        if !self.is_about_lengths(value) {
            return None;
        }
        let condition = self.condition(value, &mut Vec::new());
        let fact = self.bindings.predicate(condition.about_lengths());
        self.branch(condition, Steps::new(), Steps::new());
        Some((fact, None))
    }

    /// Adds the variables of a `let`, and measures the slices among them.
    fn introduce_parts(&mut self, pattern: &mut Pat, parts: Vec<(Ident, Fact)>) {
        self.bindings.introduce(pattern, None);
        let named = self.named(parts);
        let next = self.position.1 + 1;
        let lengths = self.measure(named).into_iter();
        self.insertions.extend(lengths.map(|length| (next, length)));
    }

    /// Describes the value of a variable if it is a result that can be followed.
    ///
    /// Returns nothing without describing anything if it is not.
    fn store(&mut self, value: &mut Expr) -> Option<Stored> {
        if self.conditions.len() != self.inherited {
            return None;
        }
        if let Some(stored) = self.bindings.find(value) {
            self.rely(value, stored, Reliance::Name);
            self.expression(value);
            return Some(stored);
        }
        let preview = self.preview(value);
        if !preview.has_outcomes || preview.is_exclusive {
            return None;
        }
        let stored = Stored {
            result: self.bindings.number(),
            is_reference: preview.is_reference,
            companion: None,
            guard: None,
            origin: None,
        };
        if self.bindings.relevant.contains(&stored.result) {
            self.result(value, Sink::Store(stored.result));
            self.stored.push(stored.result);
        } else {
            self.expression(value);
        }
        Some(stored)
    }

    /// Introduces the variable of the current statement, which holds this result.
    fn name(&mut self, name: &Ident, mut stored: Stored) {
        stored.companion = None;
        stored.guard = None;
        stored.origin = None;
        if self.bindings.is_ambiguous(name) {
            let number = self.bindings.number();
            stored.companion = Some(number);
            let companion = bindings::companion(name, number);
            self.insertions.push((self.position.1 + 1, companion));
        }
        self.bindings.store(name, Some(stored));
    }

    /// Adds evidence for a use of a stored result in front of the current statement.
    fn rely(&mut self, expression: &Expr, stored: Stored, reliance: Reliance) {
        self.expect_guard(stored);
        self.require(&bindings::evidence(expression, stored, reliance));
    }

    /// Adds statements in front of the current one that have to compile, but never run.
    fn require(&mut self, evidence: &TokenStream) {
        if !evidence.is_empty() {
            let conditions = &self.conditions;
            let statement = quote! {
                #(#conditions)*
                #[allow(
                    clippy::all,
                    clippy::pedantic,
                    clippy::restriction,
                    semicolon_in_expressions_from_macros,
                    unreachable_code,
                    unused
                )]
                if false { #evidence }
            };
            self.insertions
                .push((self.position.1, generated_statement(statement)));
        }
    }

    /// The stored result that an expression refers to, if evidence about the variable is possible.
    ///
    /// Evidence comes in front of the statement, where a pattern in it has not introduced any
    /// variable yet.
    fn provable(&self, expression: &Expr) -> Option<Stored> {
        let stored = self.bindings.find(expression)?;
        (stored.origin != Some(self.position)).then_some(stored)
    }

    /// The stored result that a pattern can give another name to, with evidence for its own name.
    fn source(&self, value: &Expr) -> Option<(Stored, TokenStream)> {
        let stored = self.bindings.find(value)?;
        let evidence = bindings::evidence(value, stored, Reliance::Name);
        Some((stored, evidence))
    }

    /// Adds the variables of a pattern within a statement.
    fn introduce(&mut self, pattern: &mut Pat, source: Option<&(Stored, TokenStream)>) {
        let stored = source.map(|(stored, _)| Stored {
            companion: None,
            guard: None,
            origin: Some(self.position),
            ..*stored
        });
        let is_stored = self.bindings.introduce(pattern, stored);
        if let Some((stored, evidence)) = source.filter(|_| is_stored) {
            self.expect_guard(*stored);
            self.require(evidence);
        }
    }

    /// The evidence for a result from before a macro borrows it, as in [`confirm_names`](Self::confirm_names).
    fn expect_guard(&mut self, stored: Stored) {
        if stored.guard.is_some() {
            self.purpose = Purpose::Check;
        }
    }

    /// Describes something with names of its own.
    fn with_names<T>(&mut self, describe: impl FnOnce(&mut Self) -> T) -> T {
        let names = self.bindings.len();
        let value = describe(self);
        self.bindings.truncate(names);
        value
    }

    /// Describes a part after which the function does not continue here, or that has no effect.
    fn aside(&mut self, describe: impl FnOnce(&mut Self)) {
        let steps = self.part(describe);
        if !steps.is_empty() {
            self.push(Kind::Aside(steps));
        }
    }

    fn expressions<'a>(&mut self, expressions: impl IntoIterator<Item = &'a mut Expr>) {
        for expression in expressions {
            self.expression(expression);
        }
    }

    fn expression(&mut self, expression: &mut Expr) {
        self.expressions += 1;
        let attributes = attributes(expression).to_vec();
        self.conditional(&attributes, |tracer| tracer.evaluate(expression));
    }

    /// Describes an expression, in the order in which its parts are evaluated.
    fn evaluate(&mut self, expression: &mut Expr) {
        match expression {
            Expr::Await(operation) => {
                let (slot, place) = self.operation(operation);
                self.push(Kind::Perform { slot, place });
            }
            Expr::Binary(operation) => self.binary(operation),
            Expr::Block(block) => match &block.label {
                Some(label) => {
                    let block = &mut block.block;
                    let (scope, steps) =
                        self.scope(Some(label), false, |tracer| tracer.block(block));
                    if !steps.is_empty() {
                        self.push(Kind::Block { scope, steps });
                    }
                }
                None => self.block(&mut block.block),
            },
            Expr::Break(jump) => {
                self.expressions(jump.expr.as_deref_mut());
                self.jump(jump.label.as_ref(), false);
            }
            Expr::Continue(jump) => self.jump(jump.label.as_ref(), true),
            Expr::ForLoop(iteration) => self.iterate(iteration),
            Expr::If(branch) => self.alternatives(branch),
            Expr::Let(condition) => {
                let value = self.source(&condition.expr);
                self.expression(&mut condition.expr);
                self.pattern(&mut condition.pat);
                self.introduce(&mut condition.pat, value.as_ref());
            }
            Expr::Loop(iteration) => {
                let label = iteration.label.as_ref();
                let (scope, body) =
                    self.scope(label, true, |tracer| tracer.block(&mut iteration.body));
                self.repeat(scope, Head::Loop, body);
            }
            Expr::Macro(invocation) => {
                let attributes = &invocation.attrs;
                let contained = self.contain(&invocation.mac);
                *expression = if attributes.is_empty() {
                    contained
                } else {
                    parse_quote!(#(#attributes)* { #contained })
                };
            }
            Expr::Match(selection) => self.selection(selection, None),
            Expr::Return(exit) => {
                if self.is_refined()
                    && let Some(value) = &mut exit.expr
                {
                    self.result(value, Sink::Return);
                } else {
                    self.expressions(exit.expr.as_deref_mut());
                    let place = Place::at(exit.return_token.span);
                    self.push(Kind::CanEnd(Ending::Either, place));
                }
                self.push(Kind::Diverge);
            }
            Expr::Try(exit) => {
                let place = Place::at(exit.question_token.span);
                self.result(&mut exit.expr, Sink::Propagate(place));
            }
            Expr::Unsafe(block) => {
                let is_unsafe = std::mem::replace(&mut self.is_unsafe, true);
                self.block(&mut block.block);
                self.is_unsafe = is_unsafe;
            }
            Expr::While(iteration) => {
                let mut condition = Condition::unknown();
                let (scope, body) = self.scope(iteration.label.as_ref(), true, |tracer| {
                    tracer.with_names(|tracer| {
                        condition = tracer.guarded(&mut iteration.cond, &mut iteration.body);
                    });
                });
                if !body.is_empty() || !condition.is_unknown() {
                    self.rest_on(&condition);
                    self.repeat(scope, Head::While(condition), body);
                }
            }
            _ => self.operands(expression),
        }
    }

    /// Describes an `if`.
    fn alternatives(&mut self, branch: &mut ExprIf) {
        let (condition, then) = self.with_names(|tracer| {
            if tracer.only_upper_bounds
                && branch.else_branch.is_none()
                && let Some(parts) = tracer.optional_if_let(branch)
            {
                return parts;
            }
            let mut condition = Condition::unknown();
            let then = tracer.part(|tracer| {
                condition = tracer.guarded(&mut branch.cond, &mut branch.then_branch);
            });
            (condition, then)
        });
        let otherwise = self.part(|tracer| {
            if let Some((_, otherwise)) = &mut branch.else_branch {
                tracer.expression(otherwise);
            }
        });
        self.branch(condition, then, otherwise);
    }

    /// Describes a block that only runs if a condition is true. Returns the condition.
    fn guarded(&mut self, condition: &mut Expr, block: &mut Block) -> Condition {
        let mut named = Vec::new();
        let condition = self.condition(condition, &mut named);
        self.block_with(named, block);
        condition
    }

    /// Describes the operand of an `.await`, and returns the slot of its grade.
    fn operation(&mut self, operation: &mut ExprAwait) -> (Ident, Place) {
        let arguments = self.arguments(&operation.base);
        self.expression(&mut operation.base);
        let place = Place::of(operation);
        let slot = self.slot(true);
        let span = place.first.resolved_at(Span::call_site());
        let base = std::mem::replace(&mut *operation.base, Expr::PLACEHOLDER);
        *operation.base = match arguments {
            Some(arguments) => {
                let callee = names::variable(&format!("callee{}", self.awaits), place.first);
                let mut call = base;
                while let Expr::Paren(parentheses) = call {
                    call = *parentheses.expr;
                }
                if let Expr::Call(call) = &mut call {
                    let function = std::mem::replace(&mut *call.func, Expr::PLACEHOLDER);
                    self.declare(&callee);
                    self.confirm_function(&function, &callee);
                    *call.func = remembered(function, &callee, span);
                }
                let sizes = arguments
                    .iter()
                    .map(|argument| Some(argument.as_ref()?.size));
                self.slices.calls.insert(slot.to_string(), sizes.collect());
                let lengths = arguments
                    .iter()
                    .map(|argument| Some(self.length(argument.as_ref()?, span)));
                let lengths = lengths.collect();
                symbols::call(call, lengths, &callee, &slot, span)
            }
            None => generated_call("recorded", None, [base, named(slot.clone())], span),
        };
        self.awaits += 1;
        (slot, place)
    }

    /// Declares a variable for the function of a call in front of the current statement.
    ///
    /// It gets its value within the statement, whose attributes also apply to the name of the function.
    fn declare(&mut self, callee: &Ident) {
        let conditions = &self.conditions;
        let statement = quote! {
            #(#conditions)*
            #[allow(unused_mut, clippy::needless_late_init)]
            let mut #callee;
        };
        self.insertions
            .push((self.position.1, generated_statement(statement)));
    }

    /// Lets the compiler confirm that the name of a function is not that of a variable from a macro.
    ///
    /// `callee` has the same type, which the arguments of the function can decide about.
    fn confirm_function(&mut self, function: &Expr, callee: &Ident) {
        if let Expr::Path(path) = function
            && let Some(name) = path.path.get_ident()
            && let Some(guard) = self.bindings.guard_since(0)
        {
            self.purpose = Purpose::Check;
            let guard = bindings::guard_of(guard);
            let variable = quote_spanned!(name.span()=> &#name);
            self.require(&quote! {
                #callee = #name;
                #guard = ::efekt::__private::same_function(#variable, #callee);
                return ::efekt::__private::never();
            });
        }
    }

    /// The lengths of the arguments if an operation is a call, and any of them is known.
    ///
    /// The function has to be an item. A variable could be a closure with the same parameters that passes
    /// them on in another order, and the types would not tell.
    fn arguments(&self, operation: &Expr) -> Option<Vec<Option<Measured>>> {
        let mut operation = operation;
        while let Expr::Paren(ExprParen { attrs, expr, .. }) = operation
            && attrs.is_empty()
        {
            operation = expr;
        }
        let Expr::Call(call) = operation else {
            return None;
        };
        let is_item = matches!(&*call.func, Expr::Path(path) if self.variables.is_item(path));
        if !is_item
            || self.is_unsafe
            || !call.attrs.is_empty()
            || call
                .args
                .iter()
                .any(|argument| !attributes(argument).is_empty())
            || call.args.len() > symbols::PARAMETERS
        {
            return None;
        }
        let lengths = call.args.iter().map(|argument| self.measured(argument));
        let lengths: Vec<_> = lengths.collect();
        lengths.iter().any(Option::is_some).then_some(lengths)
    }

    /// Describes an expression that evaluates each of its parts once.
    fn operands(&mut self, expression: &mut Expr) {
        match expression {
            Expr::Async(_)
            | Expr::Closure(_)
            | Expr::Const(_)
            | Expr::Infer(_)
            | Expr::Lit(_)
            | Expr::Path(_) => {}
            Expr::Array(array) => self.expressions(&mut array.elems),
            Expr::Assign(assignment) => {
                self.expression(&mut assignment.right);
                self.expression(&mut assignment.left);
            }
            Expr::Call(call) => {
                self.expression(&mut call.func);
                self.expressions(&mut call.args);
            }
            Expr::Cast(cast) => self.expression(&mut cast.expr),
            Expr::Field(field) => self.expression(&mut field.base),
            Expr::Group(group) => self.expression(&mut group.expr),
            Expr::Index(index) => self.index(index),
            Expr::MethodCall(_) => self.method(expression),
            Expr::Paren(parentheses) => self.expression(&mut parentheses.expr),
            Expr::Range(range) => {
                self.expressions(range.start.as_deref_mut());
                self.expressions(range.end.as_deref_mut());
            }
            Expr::RawAddr(address) => self.expression(&mut address.expr),
            Expr::Reference(reference) => self.expression(&mut reference.expr),
            Expr::Repeat(repetition) => self.expression(&mut repetition.expr),
            Expr::Struct(value) => {
                for field in &mut value.fields {
                    let attributes = field.attrs.clone();
                    self.conditional(&attributes, |tracer| tracer.expression(&mut field.expr));
                }
                self.expressions(value.rest.as_deref_mut());
            }
            Expr::Tuple(tuple) => self.expressions(&mut tuple.elems),
            Expr::Unary(operation) => self.expression(&mut operation.expr),
            _ => {
                let message = "`#[effects]` does not support this kind of expression";
                self.unsupported(expression, message);
            }
        }
    }

    /// Describes an operator, which can skip its right operand or evaluate it first.
    fn binary(&mut self, operation: &mut ExprBinary) {
        let ExprBinary {
            left, op, right, ..
        } = operation;
        match op {
            BinOp::And(_) | BinOp::Or(_) => {
                let condition = self.connective(left, op, right, &mut Vec::new());
                self.branch(condition, Steps::new(), Steps::new());
            }
            BinOp::Add(_)
            | BinOp::Sub(_)
            | BinOp::Mul(_)
            | BinOp::Div(_)
            | BinOp::Rem(_)
            | BinOp::BitXor(_)
            | BinOp::BitAnd(_)
            | BinOp::BitOr(_)
            | BinOp::Shl(_)
            | BinOp::Shr(_)
            | BinOp::Eq(_)
            | BinOp::Lt(_)
            | BinOp::Le(_)
            | BinOp::Ne(_)
            | BinOp::Ge(_)
            | BinOp::Gt(_) => {
                self.expression(left);
                self.expression(right);
            }
            _ => self.compound_assignment(left, op, right),
        }
    }

    /// Describes an assignment such as `a += b`.
    ///
    /// The compiler evaluates `b` first if the operator is a primitive one, and `a` if it is not.
    /// Only the types tell which one it is, so the contract has to hold in both cases.
    fn compound_assignment(&mut self, left: &mut Expr, operator: &BinOp, right: &mut Expr) {
        let left = self.part(|tracer| tracer.expression(left));
        let right = self.part(|tracer| tracer.expression(right));
        if !steps::depend_on_order(&left, &right) {
            self.append(right);
            self.append(left);
            return;
        }
        if steps::orders(&left).max(steps::orders(&right)) >= ORDERS {
            let message = "cannot establish the order of effects in this compound assignment, \
                           because the types decide which operand is evaluated first; evaluate the \
                           operands in separate statements";
            self.unsupported(operator, message);
        }
        self.push(Kind::AnyOrder(left, right));
    }

    /// Describes an expression that decides what follows, and adds the slices that have names if it is true.
    fn condition(&mut self, expression: &mut Expr, named: &mut Vec<Named>) -> Condition {
        if !attributes(expression).is_empty() {
            return Condition::Evaluate(self.part(|tracer| tracer.expression(expression)));
        }
        if let Expr::Let(ExprLet { pat, expr, .. }) = expression {
            let value = self.source(expr);
            let parts = self.parts(pat, expr);
            let condition = self.match_outcome(pat, expr);
            if let Some(condition) = condition.or_else(|| self.match_length(pat, expr)) {
                self.expressions += 1;
                self.introduce(pat, value.as_ref());
                named.extend(self.named(parts));
                return condition;
            }
        }
        if let Some(condition) = self.inspection(expression) {
            return condition;
        }
        if let Some(condition) = self.comparison(expression) {
            return condition;
        }
        if let Some(condition) = self.predicate(expression) {
            return condition;
        }
        match expression {
            Expr::Binary(ExprBinary {
                left,
                op: op @ (BinOp::And(_) | BinOp::Or(_)),
                right,
                ..
            }) => {
                self.expressions += 1;
                self.connective(left, op, right, named)
            }
            Expr::Group(ExprGroup { expr, .. }) | Expr::Paren(ExprParen { expr, .. }) => {
                self.expressions += 1;
                self.condition(expr, named)
            }
            Expr::Lit(ExprLit {
                lit: Lit::Bool(literal),
                ..
            }) => {
                self.expressions += 1;
                Condition::Known(literal.value)
            }
            Expr::Unary(ExprUnary {
                op: UnOp::Not(_),
                expr,
                ..
            }) => {
                self.expressions += 1;
                match self.condition(expr, named) {
                    condition if condition.is_unknown() => condition,
                    condition => Condition::Not(Box::new(condition)),
                }
            }
            _ => Condition::Evaluate(self.part(|tracer| tracer.expression(expression))),
        }
    }

    /// Describes `left && right` or `left || right`.
    fn connective(
        &mut self,
        left: &mut Expr,
        operator: &BinOp,
        right: &mut Expr,
        named: &mut Vec<Named>,
    ) -> Condition {
        let left = Box::new(self.condition(left, named));
        let right = Box::new(self.condition(right, named));
        match operator {
            _ if left.is_unknown() && right.is_unknown() => Condition::unknown(),
            BinOp::And(_) => Condition::And(left, right),
            _ => Condition::Or(left, right),
        }
    }

    fn branch(&mut self, condition: Condition, then: Steps, otherwise: Steps) {
        let is_empty = then.is_empty() && otherwise.is_empty();
        if !(is_empty && self.look(&condition)) {
            self.rest_on(&condition);
            self.push(Kind::If(condition, then, otherwise));
        }
    }

    /// Whether names have to be proved, so that outcomes can be followed.
    fn is_refined(&self) -> bool {
        self.interest != Interest::Unknown
    }

    /// Records that what happens depends on a condition.
    fn rest_on(&mut self, condition: &Condition) {
        self.is_decisive |= condition.is_about_outcome();
    }

    /// Describes a condition on which nothing depends, if that is possible without the condition.
    ///
    /// Such a look at a result must not count as a use. Otherwise, a message in the log could decide to
    /// which result the effects belong where several ways meet.
    fn look(&mut self, condition: &Condition) -> bool {
        let Some((steps, uses)) = condition.unconditional() else {
            return false;
        };
        for (result, position) in uses {
            self.bindings.disregard(result, position);
        }
        self.append(steps);
        true
    }

    /// Describes a `match`, whose value goes into the sink if there is one.
    fn selection(&mut self, selection: &mut ExprMatch, sink: Option<Sink>) {
        let ExprMatch { expr, arms, .. } = selection;
        let value = self.source(expr);
        let parts: Vec<_> = arms.iter().map(|arm| self.parts(&arm.pat, expr)).collect();
        let patterns = arms
            .iter()
            .map(|arm| (&arm.pat, arm.attrs.iter().any(capture::is_condition)));
        let outcome = self.select_outcome(patterns, expr);
        let mut lengths = None;
        if outcome.is_none() {
            lengths = self.select_length(arms, expr);
            if lengths.is_none() {
                self.expression(expr);
            }
        }
        let arms = arms.iter_mut().zip(parts).map(|(arm, parts)| {
            let Arm {
                attrs, pat, body, ..
            } = arm;
            let conditions = attrs
                .iter()
                .filter(|attribute| capture::is_condition(attribute));
            let conditions = conditions.cloned().collect();
            let mut steps = Steps::new();
            self.with_conditions(&*attrs, |tracer| {
                steps = tracer.part(|tracer| {
                    tracer.with_names(|tracer| {
                        tracer.introduce(pat, value.as_ref());
                        let named = tracer.named(parts);
                        if let Pat::Guard(PatGuard { pat, guard, .. }) = pat {
                            tracer.pattern(pat);
                            tracer.guard(guard);
                        } else {
                            tracer.pattern(pat);
                        }
                        let lengths = tracer.measure(named);
                        match sink {
                            Some(sink) => tracer.result(body, sink),
                            None => tracer.expression(body),
                        }
                        if !lengths.is_empty() {
                            **body = parse_quote!({ #(#lengths)* #body });
                        }
                    });
                });
            });
            Branch { conditions, steps }
        });
        let arms: Vec<_> = arms.collect();
        let is_idle = |arm: &Branch| arm.conditions.is_empty() && arm.steps.is_empty();
        let is_idle = !arms.is_empty() && arms.iter().all(is_idle);
        if let Some((condition, reaches)) = outcome {
            if !(is_idle && self.look(&condition)) {
                let arms = reaches.into_iter().zip(arms).collect();
                self.rest_on(&condition);
                self.push(Kind::Select(condition, arms));
            }
        } else if let Some(conditions) = lengths.filter(|_| !is_idle) {
            let unreachable = self.part(|tracer| tracer.push(Kind::Diverge));
            let arms = conditions.into_iter().zip(arms).rev();
            let steps = arms.fold(unreachable, |others, (condition, arm)| {
                self.part(|tracer| tracer.push(Kind::If(condition, arm.steps, others)))
            });
            self.append(steps);
        } else if arms.is_empty() || arms.iter().any(|arm| !arm.steps.is_empty()) {
            self.push(Kind::Either(arms));
        }
    }

    /// Describes the value of a `match` if its length decides between the arms, and returns the condition for each
    /// of them. An arm is reached if none of those before it is.
    ///
    /// Returns nothing without describing anything if the length does not decide.
    fn select_length(&mut self, arms: &[Arm], value: &mut Expr) -> Option<Vec<Condition>> {
        let subject = self.subject(value)?;
        let is_conditional = |arm: &Arm| arm.attrs.iter().any(capture::is_condition);
        if arms.iter().any(is_conditional) {
            return None;
        }
        let matched: Vec<_> = arms.iter().map(|arm| subject.matched(&arm.pat)).collect();
        if matched.iter().all(Matched::is_unknown) {
            return None;
        }
        for matched in &matched {
            self.prove_names(&matched.variables);
            self.prove_literal(matched.literal);
        }
        self.examine(value, &subject);
        let size = subject.measured().size;
        Some(
            matched
                .iter()
                .map(|matched| matched.condition(size))
                .collect(),
        )
    }

    /// Describes the guards in a pattern, which are not necessarily evaluated.
    fn pattern(&mut self, pattern: &mut Pat) {
        let mut guards = Guards(Vec::new());
        guards.visit_pat_mut(pattern);
        for guard in guards.0 {
            self.aside(|tracer| tracer.guard(guard));
        }
    }

    /// Describes a guard.
    ///
    /// A guard can be evaluated any number of times, once for each alternative that matches, so it
    /// cannot perform an operation.
    fn guard(&mut self, guard: &mut Expr) {
        let awaits = self.awaits;
        let original = guard.clone();
        self.expression(guard);
        if self.awaits != awaits {
            let message = "`#[effects]` does not support `.await` in a guard; use an `if` within \
                           the arm instead";
            self.unsupported(&original, message);
        }
    }

    fn repeat(&mut self, scope: usize, head: Head, body: Steps) {
        self.push(Kind::Loop(Loop {
            scope,
            head,
            body,
            conditions: self.conditions.clone(),
        }));
    }

    /// Describes a `for`, and finds out how often it runs its body.
    fn iterate(&mut self, iteration: &mut ExprForLoop) {
        let ExprForLoop {
            label,
            pat,
            expr,
            body,
            ..
        } = iteration;
        let can_be_constant = self.constants == Constants::Followed && !self.is_unsafe;
        let is_constant =
            |expression: &Expr| can_be_constant && self.variables.is_constant(expression);
        let chain = Chain::of(expr, &is_constant);
        let length = self.visited(&chain);
        let count = iterations::Count::of(chain.base, &self.variables, self.is_unsafe);
        let count = count.filter(|_| chain.is_empty() || iterations::is_range(chain.base));
        let count = count.and_then(|count| count.adapted(&chain));
        let (is_whole, literal, selection) = (chain.is_whole(), chain.literal(), chain.selection());
        let limit = match &selection {
            Some(selection) => chain.is_limited().then(|| selection.limit()),
            None => chain
                .window(None)
                .and_then(|window| window.limit)
                .map(adapters::limited),
        };
        let window = length.as_ref().map(|length| {
            let window = chain.window(Some(length.size));
            window.unwrap_or_else(|| Window::of(Some(length.size)))
        });
        let evidence = chain.evidence();
        self.expression(expr);
        let (scope, body) = self.scope(label.as_ref(), true, |tracer| {
            tracer.with_names(|tracer| {
                tracer.pattern(pat);
                tracer.bindings.introduce(pat, None);
                tracer.block(body);
            });
        });
        if body.is_empty() {
            return;
        }
        self.prove_literal(literal);
        let mut slot = None;
        let span = Place::of(expr).first.resolved_at(Span::call_site());
        if let Some((count, elements)) = count {
            let slot = slot.insert(self.slot(false));
            let base = evidence.base(expr);
            let iterator = without_parentheses(std::mem::replace(base, Expr::PLACEHOLDER));
            *base = count.wrap(&iterator, &elements, slot);
            evidence.require(expr, span);
        } else if let Some(length) = length {
            self.slices.needs_cases |= !is_whole;
            evidence.require(expr, span);
            let iterator = std::mem::replace(&mut **expr, Expr::PLACEHOLDER);
            **expr = if self.slices.is_divided {
                let iterator = self.known(iterator, &length, span);
                match selection {
                    Some(selection) => {
                        let slot = slot.insert(self.slot(false)).clone();
                        let selection = selection.into_type();
                        let generics = Some(quote!(#selection, _));
                        generated_call("selected", generics, [iterator, named(slot)], span)
                    }
                    None => generated_call("visited", None, [iterator], span),
                }
            } else {
                let length = self.length(&length, span);
                let slot = slot.insert(self.slot(false)).clone();
                generated_call("iterated", None, [iterator, length, named(slot)], span)
            };
        } else if let Some(limit) = limit {
            let slot = slot.insert(self.slot(false));
            evidence.record(expr, &limit, slot, span);
        }
        self.repeat(scope, Head::For { slot, window }, body);
    }

    /// The slice whose elements an iterator visits, or some of them.
    fn visited(&self, chain: &Chain) -> Option<Measured> {
        let (operand, is_iterator) = iterations::slice_of(chain.base)?;
        let length = match operand {
            Operand::Slice(slice) => slices::place(slice, &|name| self.bindings.measured(name)),
            Operand::Length(length) => self.bindings.length(length),
        };
        let is_followed = |length: &Measured| {
            if chain.is_whole() {
                self.is_exact(length)
            } else {
                self.is_mentioned(length)
            }
        };
        length.filter(|length| (is_iterator || chain.is_empty()) && is_followed(length))
    }

    /// Describes a `break` or a `continue`.
    ///
    /// Several scopes around the jump can have a label with this name. The innermost one is the
    /// target, unless one of the names comes from a macro. Names do not tell where they come from, so
    /// each of these scopes counts as a target.
    fn jump(&mut self, label: Option<&Lifetime>, is_continue: bool) {
        let scopes: Vec<_> = if let Some(label) = label {
            let name = Some(label.ident.unraw());
            let scopes = self.scopes.iter().filter(|scope| scope.label == name);
            scopes.map(|scope| scope.number).collect()
        } else {
            let innermost = self.scopes.iter().rfind(|scope| scope.is_loop);
            innermost.map(|scope| scope.number).into_iter().collect()
        };
        if let Some(label) = label
            && scopes.is_empty()
        {
            let message = if is_continue {
                "`#[effects]` cannot find the label of this `continue`"
            } else {
                "`#[effects]` cannot find the label of this `break`"
            };
            self.unsupported(label, message);
        }
        self.push(Kind::Jump(Jump {
            scopes,
            is_continue,
            conditions: self.conditions.clone(),
        }));
        self.push(Kind::Diverge);
    }

    /// Keeps a macro that is a statement from changing the control flow without being noticed.
    ///
    /// Only the compiler knows what a macro expands to. Within a closure that returns a type of its
    /// own, a hidden `return`, `?`, `break` or `.await` does not compile. The closure contains a copy
    /// and never runs, because the statement can declare variables for the code after it.
    ///
    /// A macro with the name of a standard one has to be an expression, which declares nothing. The
    /// compiler accepts nothing else in parentheses.
    fn confine(&mut self, invocation: &Macro, semicolon: Option<Token![;]>) {
        self.reject_jumps(invocation);
        let matters = self.is_refined() || self.bindings.is_informed();
        let is_expression = matters && invocation::is_known(&invocation.path);
        let copy = if is_expression {
            quote!((#invocation);)
        } else {
            quote!(#invocation #semicolon)
        };
        self.require(&quote! {
            let _ = ::efekt::__private::impossible();
            let _ = || -> ::efekt::__private::Contained<()> {
                #copy
                ::efekt::__private::Contained(())
            };
        });
        if is_expression {
            return;
        }
        let guard = self.bindings.guard();
        let statement = quote! {
            #[allow(clippy::all, clippy::pedantic, clippy::restriction, unused)]
            let #guard: ::efekt::__private::DeclaredBeforeMacro<'_>;
        };
        self.insertions
            .push((self.position.1, generated_statement(statement)));
    }

    /// Lets the compiler confirm that the names in the current statement do not come from a macro.
    ///
    /// The variables are borrowed in this body, which could then need more memory. So it never runs.
    fn confirm_names(&mut self) {
        for confirmation in std::mem::take(&mut self.confirmations) {
            self.purpose = Purpose::Check;
            self.require(&confirmation.into_token_stream());
        }
    }

    /// Keeps a macro that is an expression from changing the control flow without being noticed.
    ///
    /// It is evaluated in the closure, so that the compiler can infer its type. That would change what
    /// the function does if the macro expands to a place, or moves a variable only sometimes. So this
    /// body never runs.
    fn contain(&mut self, invocation: &Macro) -> Expr {
        self.reject_jumps(invocation);
        if invocation::is_diverging(&invocation.path) {
            self.push(Kind::Diverge);
            return parse_quote! {
                match (|| -> ::core::convert::Infallible { #invocation })() {}
            };
        }
        self.purpose = Purpose::Check;
        parse_quote! {
            (|| -> ::efekt::__private::Contained<_> {
                ::efekt::__private::Contained(#invocation)
            })().0
        }
    }

    fn reject_jumps(&mut self, invocation: &Macro) {
        let is_standard = invocation::is_known(&invocation.path);
        if let Some(token) = find_jump(invocation.tokens.clone(), is_standard) {
            let message = "`#[effects]` cannot track this within a macro; bind the result to a \
                           variable before the macro";
            self.unsupported(&token, message);
        }
    }
}

/// Finds an `.await` in the arguments of a macro, and any other jump if the macro is a known one.
///
/// The arguments of other macros are not necessarily expressions.
fn find_jump(tokens: TokenStream, is_known: bool) -> Option<TokenTree> {
    tokens.into_iter().find_map(|token| {
        let is_jump = match &token {
            TokenTree::Group(group) => return find_jump(group.stream(), is_known),
            TokenTree::Ident(ident) => ident == "await" || (is_known && ident == "return"),
            TokenTree::Punct(punct) => is_known && punct.as_char() == '?',
            TokenTree::Literal(_) => false,
        };
        is_jump.then_some(token)
    })
}

/// Whether a statement is a macro that could declare items, which exist in the whole block.
fn can_declare(statement: &Stmt) -> bool {
    matches!(statement, Stmt::Macro(StmtMacro { mac, .. }) if !invocation::is_known(&mac.path))
}

/// Collects the guards in a pattern.
struct Guards<'a>(Vec<&'a mut Expr>);

impl<'a> Guards<'a> {
    fn visit_pat_mut(&mut self, pattern: &'a mut Pat) {
        match pattern {
            Pat::Guard(PatGuard { pat, guard, .. }) => {
                self.visit_pat_mut(pat);
                self.0.push(guard);
            }
            Pat::Ident(pattern) => {
                if let Some((_, pattern)) = &mut pattern.subpat {
                    self.visit_pat_mut(pattern);
                }
            }
            Pat::Or(pattern) => self.visit_all(&mut pattern.cases),
            Pat::Paren(pattern) => self.visit_pat_mut(&mut pattern.pat),
            Pat::Reference(pattern) => self.visit_pat_mut(&mut pattern.pat),
            Pat::Slice(pattern) => self.visit_all(&mut pattern.elems),
            Pat::Struct(pattern) => {
                for field in &mut pattern.fields {
                    self.visit_pat_mut(&mut field.pat);
                }
            }
            Pat::Tuple(pattern) => self.visit_all(&mut pattern.elems),
            Pat::TupleStruct(pattern) => self.visit_all(&mut pattern.elems),
            Pat::Type(pattern) => self.visit_pat_mut(&mut pattern.pat),
            _ => {}
        }
    }

    fn visit_all<P>(&mut self, patterns: &'a mut Punctuated<Pat, P>) {
        for pattern in patterns {
            self.visit_pat_mut(pattern);
        }
    }
}

macro_rules! attributes {
    ($expression:expr, $($variant:ident)*) => {
        match $expression {
            $(Expr::$variant(expression) => &expression.attrs,)*
            _ => &[],
        }
    };
}

fn attributes(expression: &Expr) -> &[Attribute] {
    attributes!(
        expression,
        Array Assign Async Await Binary Block Break Call Cast Closure Const Continue Field ForLoop
        Group If Index Infer Let Lit Loop Macro Match MethodCall Paren Path Range RawAddr Reference
        Repeat Return Struct Try TryBlock Tuple Unary Unsafe While Yield
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::environment::compact;
    use quote::format_ident;

    fn trace(body: Block) -> syn::Result<(Block, Flow)> {
        trace_with(parse_quote!(#[effects()]), body)
    }

    /// Traces a body whose contract depends on the outcome.
    fn trace_outcomes(body: Block) -> syn::Result<(Block, Flow)> {
        trace_with(parse_quote!(#[effects(on_ok(), on_err())]), body)
    }

    fn trace_with(contract: Attribute, mut body: Block) -> syn::Result<(Block, Flow)> {
        let contract = Grade::take_contract(&mut vec![contract])?;
        let mut signature = parse_quote!(async fn example(parameter: usize));
        let environment = parse_quote!(env);
        let contract = contract.expect("a contract");
        let flow = Flow::trace(&mut signature, &environment, &mut body, &contract, None)?;
        Ok((body, flow))
    }

    /// Returns the functions that the checks call, in the order in which they appear.
    fn calls(body: Block) -> Vec<String> {
        let (_, flow) = trace(body).expect("a supported body");
        calls_of(&flow)
    }

    fn outcome_calls(body: Block) -> Vec<String> {
        let (_, flow) = trace_outcomes(body).expect("a supported body");
        calls_of(&flow)
    }

    fn calls_of(flow: &Flow) -> Vec<String> {
        let checks = compact(&flow.checks);
        let calls = checks.split("::efekt::__private::").skip(1);
        let is_name = |character: char| character.is_alphanumeric() || character == '_';
        let name = |call: &str| {
            call.split(|character| !is_name(character))
                .next()
                .map(str::to_owned)
        };
        calls.filter_map(name).collect()
    }

    fn message(body: Block) -> String {
        trace(body).err().expect("an unsupported body").to_string()
    }

    fn rewritten(body: Block) -> String {
        let (body, _) = trace(body).expect("a supported body");
        compact(body).replace("::efekt::__private::", "")
    }

    #[test]
    fn every_operation_is_recorded_in_its_own_slot() {
        let body = parse_quote!({
            first(second().await).await?;
            async { third().await }
        });
        let (body, flow) = trace(body).unwrap();
        assert_eq!(
            compact(body).replace("::efekt::__private::", ""),
            "{recorded(first(recorded(second(),__efekt_slot0).await),__efekt_slot1).await?;\
             async{third().await}}",
        );
        let slots = compact(flow.slots);
        assert_eq!(
            slots.replace("::efekt::__private::", ""),
            "let(__efekt_slot0,(__efekt_slot1,()))=link::<(),(_,(_,()))>(__efekt_contract);",
        );
    }

    /// A loop describes one iteration for all of them, and once more where it can be left. One of the
    /// descriptions can be unreachable, and must not decide about the other one.
    #[test]
    fn every_mention_of_an_operation_has_its_own_position() {
        let (_, flow) = trace(parse_quote!({
            first().await;
            for id in ids {
                load(id).await?;
            }
        }))
        .unwrap();
        let slots = compact(flow.slots);
        let names = "(__efekt_slot0,((__efekt_slot1,__efekt_slot1_1),";
        assert!(slots.contains(names), "{slots}");
        let checks = compact(flow.checks);
        for name in ["slot0)", "slot1)", "slot1_1)"] {
            assert_eq!(checks.matches(name).count(), 1, "{name} in {checks}");
        }
    }

    #[test]
    fn a_loop_that_only_performs_operations_is_not_described_as_an_iteration() {
        let expected = ["begin", "spend_each", "UNKNOWN", "can_end"];
        for body in [
            parse_quote!({
                for id in ids {
                    load(id).await;
                }
            }),
            parse_quote!({
                for id in ids {
                    let _ = load(id).await;
                    log(id);
                }
            }),
        ] {
            assert_eq!(calls(body), expected);
        }
        for body in [
            parse_quote!({
                for id in ids {
                    load(id).await?;
                }
            }),
            parse_quote!({
                for id in ids {
                    if skip {
                        continue;
                    }
                    load(id).await;
                }
            }),
            parse_quote!({ while load().await {} }),
        ] {
            let calls = calls(body);
            assert!(calls.contains(&"repeat".to_owned()), "{calls:?}");
        }
    }

    #[test]
    fn a_state_is_checked_after_each_operation_and_at_each_exit() {
        let expected = ["begin", "spend", "can_end"];
        assert_eq!(calls(parse_quote!({ load().await })), expected);
        let expected = [
            "begin",
            "attempt",
            "can_end",
            "unreachable",
            "can_end",
            "unreachable",
        ];
        assert_eq!(
            calls(parse_quote!({
                return load().await?;
            })),
            expected
        );
    }

    #[test]
    fn what_never_runs_is_not_described() {
        for exit in [
            quote!(return 1),
            quote!(panic!()),
            quote!(loop {}),
            quote!(match never {}),
            quote!(if skip { return 1 } else { panic!() }),
        ] {
            let body = parse_quote!({ #exit; load().await; loop { save().await?; } });
            let calls = calls(body);
            let is_operation = |call: &&String| ["after", "attempt"].contains(&&***call);
            assert_eq!(
                calls.iter().filter(is_operation).count(),
                0,
                "{exit}: {calls:?}"
            );
        }
    }

    #[test]
    fn a_variable_costs_nothing_if_nobody_inspects_its_result() {
        for body in [
            quote!({
                let result = load().await;
                let other = result;
                save(&other).await
            }),
            quote!({
                {
                    let result = load().await;
                }
                let result = save(1).await;
                Ok(1)
            }),
        ] {
            let (_, flow) = trace_outcomes(parse_quote!(#body)).unwrap();
            let checks = compact(&flow.checks);
            assert!(!checks.contains("__efekt_success") && !checks.contains("::fresh("));
        }
    }

    #[test]
    fn a_stored_result_is_described_where_it_is_inspected() {
        let stored = ["begin", "attempt"];
        let returned = [
            "can_succeed",
            "unreachable",
            "can_fail",
            "unreachable",
            "unreachable",
        ];
        let expected = [&stored[..], &returned].concat();
        for body in [
            quote!({
                let result = load().await;
                result
            }),
            quote!({
                let result: Result<u8, u8> = (load().await);
                return (result);
            }),
            quote!({
                let result = &load().await;
                let other = result;
                { *other }
            }),
        ] {
            assert_eq!(outcome_calls(parse_quote!(#body)), expected, "{body}");
        }
    }

    fn tokens(stream: TokenStream) -> usize {
        let count = |token| match token {
            TokenTree::Group(group) => 1 + tokens(group.stream()),
            _ => 1,
        };
        stream.into_iter().map(count).sum()
    }

    /// The number of tokens is what the compiler has to check.
    #[test]
    fn a_description_grows_in_proportion_to_the_number_of_results_that_are_open() {
        let size = |count: usize, is_reversed: bool, inspection: &dyn Fn(&Ident) -> TokenStream| {
            let names: Vec<_> = (0..count).map(|index| format_ident!("r{index}")).collect();
            let mut order = names.clone();
            if is_reversed {
                order.reverse();
            }
            let inspections = order.iter().map(inspection);
            let body = parse_quote!({
                #(let #names = load().await;)*
                #(#inspections)*
                Ok(1)
            });
            let (_, flow) = trace_outcomes(body).unwrap();
            tokens(flow.checks)
        };
        let inspections: [&dyn Fn(&Ident) -> TokenStream; 3] = [
            &|name| quote!(#name?;),
            &|name| quote!(match #name { Ok(_) => {} Err(_) => save().await? }),
            &|name| quote!(if #name.is_ok() { save().await?; }),
        ];
        for inspection in inspections {
            for is_reversed in [false, true] {
                let [ten, twenty, forty] =
                    [10, 20, 40].map(|count| size(count, is_reversed, inspection));
                let (first, second) = (twenty - ten, forty - twenty);
                assert!(second * 10 < first * 23, "{ten}, {twenty}, {forty}");
            }
        }
    }

    #[test]
    fn results_are_identified_by_the_place_of_their_variables() {
        let known = |body: TokenStream| {
            let calls = outcome_calls(parse_quote!(#body));
            calls.iter().any(|call| call == "attempt")
        };
        assert!(known(quote!({
            let r = load().await;
            {
                let r = 1;
            }
            r
        })));
        assert!(known(quote!({
            let r = load().await;
            {
                fn r() {}
            }
            r
        })));
        assert!(!known(quote!({
            let r = load().await;
            {
                let r = check();
                r
            }
        })));
        assert!(!known(quote!({
            let r = load().await;
            let (r, _) = check();
            r
        })));
        assert!(!known(quote!({
            let r = load().await;
            let mut r = r;
            r
        })));
        assert!(!known(quote!({
            let r = load().await;
            let r = &mut { r };
            *r
        })));
        assert!(!known(quote!({
            let r = load().await;
            {
                use other::*;
                r
            }
        })));
        assert!(!known(quote!({
            let r = load().await;
            {
                use other::r;
                r
            }
        })));
        assert!(!known(quote!({
            let r = load().await;
            let p!() = 1;
            r
        })));
        assert!(known(quote!({
            let r = load().await;
            log!(r = 1);
            r
        })));
    }

    /// Such an attribute can add other items, which can have any name.
    #[test]
    fn an_unknown_attribute_hides_every_name() {
        let known = |item: TokenStream| {
            let body = parse_quote!({ let r = load().await; { #item r } });
            outcome_calls(body).contains(&"attempt".to_owned())
        };
        assert!(known(quote!(
            #[allow(unused)]
            #[cfg(test)]
            fn helper() {}
        )));
        assert!(known(quote!(
            #[doc = "text"]
            mod helper {}
        )));
        assert!(!known(quote!(
            #[derive(Debug)]
            struct Helper;
        )));
        assert!(!known(quote!(
            #[generate]
            fn helper() {}
        )));
        assert!(!known(quote!(
            #[cfg_attr(test, generate)]
            use std::fmt;
        )));
        assert!(!known(quote!(
            extern crate core;
        )));
    }

    #[test]
    fn a_name_that_several_things_have_comes_with_evidence() {
        let has_evidence = |body: TokenStream| {
            let (body, _) = trace_outcomes(parse_quote!(#body)).unwrap();
            compact(body).contains("is_companion")
        };
        assert!(!has_evidence(quote!({
            let r = load().await;
            let other = r;
            other
        })));
        assert!(has_evidence(quote!({
            let r = load().await;
            let r = r;
            r
        })));
        assert!(has_evidence(quote!({
            let parameter = load().await;
            parameter
        })));
        assert!(has_evidence(quote!({
            let r#env = load().await;
            env
        })));
    }

    /// Returns the body of a function whose contract depends on the length of `ids`.
    fn rewritten_slices(mut body: Block) -> String {
        let contract = parse_quote!(#[effects(Read = exactly(ids.len()))]);
        let contract = Grade::take_contract(&mut vec![contract]).unwrap().unwrap();
        let mut signature = parse_quote!(async fn example(ids: &[u64], others: &[u64]));
        let environment = parse_quote!(env);
        let symbols = Symbols::of(&mut signature, &contract).unwrap();
        let symbols = symbols.as_ref();
        Flow::trace(&mut signature, &environment, &mut body, &contract, symbols).unwrap();
        compact(body).replace("::efekt::__private::", "")
    }

    #[test]
    fn a_variable_that_says_something_about_a_length_is_proved_where_it_is_used() {
        let body = rewritten_slices(parse_quote!({
            let n = ids.len();
            let some = n > 0;
            if some {
                read(ids[0]).await;
            }
            for index in 0..n {
                read(ids[index]).await;
            }
        }));
        for part in [
            "let__efekt_length_n=known(",
            "letsome=known(n>0,__efekt_length_n,",
            "let__efekt_length_some=fact::<0>();",
            "ifknown(some,__efekt_length_some,fact::<0>()){",
            "visited(known(0..n,__efekt_length_n,",
        ] {
            assert!(body.contains(part), "{part} is not in {body}");
        }
    }

    #[test]
    fn a_variable_is_not_followed_if_its_proof_could_belong_to_another_one() {
        let is_followed = |statements: TokenStream| {
            let body = parse_quote!({
                #statements
                for index in 0..n {
                    read(index).await;
                }
            });
            let body = rewritten_slices(body);
            body.contains("visited(") || body.contains("iterated(")
        };
        assert!(is_followed(quote!(let n = ids.len();)));
        assert!(is_followed(quote!(let n = 3; let n = ids.len();)));
        assert!(is_followed(
            quote!(let n = ids.is_empty(); let n = ids.len();)
        ));
        assert!(!is_followed(quote!(let n = ids.len(); let n = 3;)));
        assert!(!is_followed(
            quote!(let n = ids.len(); let n = 3; let n = ids.len();)
        ));
        assert!(!is_followed(quote!(let mut n = ids.len();)));
        assert!(!is_followed(quote!(let ref n = ids.len();)));
        assert!(!is_followed(quote!(let n; n = ids.len();)));
        assert!(!is_followed(quote!(#[cfg(test)] let n = ids.len();)));
        assert!(!is_followed(quote!(let (n, _) = (ids.len(), 1);)));
        assert!(!is_followed(quote!(let n = ids.len() as usize;)));
        assert!(!is_followed(quote!(let n = ids.len().min(3);)));
    }

    #[test]
    fn a_literal_that_could_overflow_is_proved() {
        let is_proved = |body| {
            rewritten_slices(body).contains("usize::MAXas::core::primitive::u128>=70000u128")
        };
        assert!(is_proved(parse_quote!({
            for id in ids.iter().skip(70_000) {
                read(id).await;
            }
        })));
        assert!(is_proved(parse_quote!({
            if ids.len() >= 70_000 {
                read(1).await;
            }
        })));
        assert!(is_proved(parse_quote!({
            match ids.len() {
                0..=70_000 => {}
                _ => read(1).await,
            }
        })));
        assert!(is_proved(parse_quote!({
            for id in ids.iter().take(70_000) {
                read(id).await;
            }
        })));
        assert!(is_proved(parse_quote!({
            for _ in (0..10).take(70_000) {
                read(1).await;
            }
        })));
        assert!(!is_proved(parse_quote!({
            for id in ids.iter().take(7) {
                read(id).await;
            }
        })));
    }

    #[test]
    fn an_iteration_is_described_on_its_own_before_its_loop() {
        let body = parse_quote!({
            for id in ids {
                load(id).await?;
            }
        });
        let iteration = ["begin", "fresh", "outcomes"];
        let repetition = ["repeat", "UNKNOWN", "attempt", "can_end", "unreachable"];
        let end = ["can_end"];
        assert_eq!(calls(body), [&iteration[..], &repetition, &end].concat());
    }

    #[test]
    fn each_outcome_is_checked_where_it_is_returned() {
        let start = ["begin"];
        let operation = ["attempt"];
        let returned = [
            "can_succeed",
            "unreachable",
            "can_fail",
            "unreachable",
            "unreachable",
        ];
        let expected = [&start[..], &operation, &returned].concat();
        for body in [
            parse_quote!({ load().await }),
            parse_quote!({ ({ load().await }).map(drop) }),
        ] {
            assert_eq!(outcome_calls(body), expected);
        }

        let success = ["can_succeed", "unreachable"];
        let expected = [&start[..], &success].concat();
        assert_eq!(outcome_calls(parse_quote!({ Ok(1) })), expected);
        let failure = ["can_fail", "unreachable"];
        let expected = [&start[..], &failure].concat();
        assert_eq!(outcome_calls(parse_quote!({ Result::Err(1) })), expected);

        let unknown = ["can_succeed", "can_fail", "unreachable"];
        let expected = [&start[..], &unknown].concat();
        for body in [
            parse_quote!({ success(1) }),
            parse_quote!({ Status::Ok(1) }),
            parse_quote!({ Ok(1).and_then(check) }),
            parse_quote!({ (&Ok(1)).map(check) }),
            parse_quote!({ ({ &Ok(1) }).map(check) }),
            parse_quote!({ Ok }),
        ] {
            assert_eq!(outcome_calls(body), expected);
        }
    }

    #[test]
    fn a_name_is_proved_where_it_is_relied_on() {
        let has_proof = |(body, _): (Block, Flow)| compact(body).contains("is_variant");
        let outcomes: [Block; 4] = [
            parse_quote!({ Ok(1) }),
            parse_quote!({ return Err(1) }),
            parse_quote!({ if let Err(_) = load().await {} }),
            parse_quote!({
                match load().await {
                    Ok(_) => {}
                    Err(_) => {}
                }
            }),
        ];
        for body in outcomes {
            assert!(!has_proof(trace(body.clone()).unwrap()));
            assert!(has_proof(trace_outcomes(body).unwrap()));
        }
        let others: [Block; 4] = [
            parse_quote!({ load().await }),
            parse_quote!({ Status::Ok(1) }),
            parse_quote!({
                let result = load().await?;
                success(result)
            }),
            parse_quote!({
                match status {
                    Ok(_) => {}
                    Err(_) => {}
                }
            }),
        ];
        for body in others {
            assert!(!has_proof(trace_outcomes(body).unwrap()));
        }
    }

    /// The first description is only complete if no outcome decides about anything.
    #[test]
    fn a_contract_without_outcomes_relies_on_names_only_if_they_matter() {
        let is_proved = |body: &str| {
            let body = trace(syn::parse_str(body).unwrap()).unwrap().0;
            let body = compact(body);
            body.contains("is_variant") || body.contains("type_of")
        };
        let decisions = [
            "{ let result = load().await; if result.is_err() { load().await?; } }",
            "{ let result = load().await; if result.is_err() && skip { return; } }",
            "{ let result = load().await; for id in ids { if result.is_err() { continue; } } }",
            "{ let result = load().await; while result.is_ok() { load().await?; } }",
            "{ let result = load().await; let Ok(value) = result else { return; }; }",
            "{ match load().await { Ok(_) => {} Err(_) => { load().await?; } } }",
            "{ match load().await { Ok(value) => value, Err(_) => return } }",
            "{ let value = if let Ok(value) = load().await { value } else { return }; }",
            "{ let result = load().await; if result.is_err() { load().await?; } Err(1)? }",
            "{ Err(1)?; }",
            "{ let result = Ok(1); result? }",
        ];
        for body in decisions {
            assert!(is_proved(body), "{body}");
        }
        let others = [
            "{ let result = load().await; if result.is_err() { log(1); } result }",
            "{ let result = load().await; if let Err(error) = &result { log(error); } result }",
            "{ let result = load().await; result? }",
            "{ let result = load().await; matches!(result, Ok(_)) }",
            "{ if let Err(error) = load().await { log(error); } Ok(1) }",
            "{ match load().await { Ok(value) => value, Err(_) => 0 } }",
            "{ let result = Ok(1); load().await?; result }",
            "{ if ready { load().await?; } return Ok(1); }",
        ];
        for body in others {
            assert!(!is_proved(body), "{body}");
        }
    }

    /// Without a difference between the outcomes, nobody has to know which one the function has.
    #[test]
    fn a_contract_without_outcomes_does_not_rely_on_what_is_returned() {
        let body: Block = parse_quote!({
            let result = load().await;
            if result.is_err() {
                return Err(load().await?);
            }
            Ok(1)
        });
        let proofs = |(body, _): (Block, Flow)| compact(body).matches("is_variant").count();
        assert_eq!(proofs(trace(body.clone()).unwrap()), 0);
        assert_ne!(proofs(trace_outcomes(body).unwrap()), 0);
    }

    /// Looking at a result has no cost if nothing follows from it.
    #[test]
    fn an_outcome_without_consequences_is_not_followed() {
        let simple = calls(parse_quote!({
            let result = load().await;
            result
        }));
        assert_eq!(simple, ["begin", "spend", "can_end"]);
        for body in [
            parse_quote!({
                let result = load().await;
                if result.is_err() {
                    log(1);
                }
                result
            }),
            parse_quote!({
                match load().await {
                    Ok(value) => value,
                    Err(_) => 0,
                }
            }),
        ] {
            assert_eq!(calls(body), simple);
        }
    }

    #[test]
    fn the_description_of_nested_loops_does_not_grow_exponentially() {
        let length = |depth| {
            let body = (0..depth).fold(
                quote!(load().await?;),
                |body, _| quote!(for id in 0..4 { #body if skip { continue; } }),
            );
            calls(parse_quote!({ #body })).len()
        };
        let (short, long) = (length(5), length(10));
        assert!(long < 5 * short, "{short} calls, {long} calls");
    }

    #[test]
    fn a_macro_cannot_change_the_control_flow() {
        assert_eq!(
            rewritten(parse_quote!({
                log!("text");
                vec![1]
            })),
            "{#[allow(clippy::all,clippy::pedantic,clippy::restriction,\
             semicolon_in_expressions_from_macros,unreachable_code,unused)]\
             iffalse{let_=impossible();let_=||->Contained<()>{log!(\"text\");Contained(())};}\
             #[allow(clippy::all,clippy::pedantic,clippy::restriction,unused)]\
             let__efekt_guard0:DeclaredBeforeMacro<'_>;\
             log!(\"text\");\
             (||->Contained<_>{Contained(vec![1])})().0}",
        );
        assert_eq!(
            rewritten(parse_quote!({ std::todo!() })),
            "{match(||->::core::convert::Infallible{std::todo!()})(){}}",
        );
        let expected = "`#[effects]` cannot track this within a macro; bind the result to a \
                        variable before the macro";
        assert_eq!(message(parse_quote!({ log!(load().await) })), expected);
        assert_eq!(message(parse_quote!({ vec![load()?] })), expected);
        assert_eq!(message(parse_quote!({ assert!(return) })), expected);
    }

    #[test]
    fn a_compound_assignment_is_described_in_both_orders_if_an_operand_can_be_skipped() {
        let exits: [(Expr, usize); 9] = [
            (parse_quote!(load()?), 2),
            (parse_quote!(return load()), 1),
            (parse_quote!({ break 'block }), 1),
            (parse_quote!(if skip { continue } else { 0 }), 2),
            (parse_quote!(panic!()), 1),
            (
                parse_quote!(match id {
                    _ if load()? => 1,
                    _ => 2,
                }),
                2,
            ),
            (parse_quote!(loop {}), 1),
            (
                parse_quote!({
                    while true {}
                    1
                }),
                1,
            ),
            (parse_quote!(match never {}), 1),
        ];
        let operation: Expr = parse_quote!(save().await);
        let operators: [BinOp; 10] = [
            parse_quote!(+=),
            parse_quote!(-=),
            parse_quote!(*=),
            parse_quote!(/=),
            parse_quote!(%=),
            parse_quote!(^=),
            parse_quote!(&=),
            parse_quote!(|=),
            parse_quote!(<<=),
            parse_quote!(>>=),
        ];
        let operations = |assignment: TokenStream| {
            let body = parse_quote!({ 'a: loop { 'block: { #assignment } } });
            let is_operation = |call: &&String| ["spend", "within_budget"].contains(&&***call);
            calls(body).iter().filter(is_operation).count()
        };
        for operator in operators {
            for (exit, count) in &exits {
                assert_eq!(operations(quote!(a[#exit] #operator #operation;)), *count);
                assert_eq!(operations(quote!(a[#operation] #operator #exit;)), *count);
                for (other, _) in &exits {
                    let assignment = quote!(a[#exit] #operator #other;);
                    let body = parse_quote!({ 'a: loop { 'block: { #assignment } } });
                    let orders = calls(body).into_iter().filter(|call| call == "either");
                    assert!(orders.count() > 0, "{assignment}");
                }
            }
            assert_eq!(operations(quote!(a[#operation] #operator #operation;)), 2);
            assert_eq!(operations(quote!(a[f(1)] #operator #operation;)), 1);
        }
    }

    #[test]
    fn compound_assignments_cannot_be_nested_too_deeply() {
        let nested = |depth| {
            let assignment = quote!(a[load()?] += save().await);
            let assignment = (0..depth).fold(
                assignment,
                |inner, _| quote!(a[load()?] += { #inner; save().await }),
            );
            trace(parse_quote!({ #assignment; }))
        };
        assert!(nested(2).is_ok());
        let expected = "cannot establish the order of effects in this compound assignment, because \
                        the types decide which operand is evaluated first; evaluate the operands \
                        in separate statements";
        assert_eq!(nested(3).err().expect("an error").to_string(), expected);
    }

    #[test]
    fn a_break_can_leave_every_block_whose_label_has_the_name() {
        let arrivals = |body| calls(body).iter().filter(|call| **call == "arrive").count();
        assert_eq!(
            arrivals(parse_quote!({
                'a: {
                    'b: {
                        break 'a;
                    }
                }
            })),
            1
        );
        assert_eq!(
            arrivals(parse_quote!({
                'a: {
                    'a: {
                        break 'a;
                    }
                }
            })),
            2
        );
        assert_eq!(
            arrivals(parse_quote!({
                'r#a: {
                    break 'a;
                }
            })),
            1
        );
        assert_eq!(
            arrivals(parse_quote!({
                'a: {
                    'a: loop {
                        break 'r#a;
                    }
                }
            })),
            2
        );
        assert_eq!(
            message(parse_quote!({
                'a: {
                    break 'b;
                }
            })),
            "`#[effects]` cannot find the label of this `break`",
        );
    }

    #[test]
    fn a_fragment_of_a_macro_keeps_its_limits() {
        let fragment = |expression: TokenStream| {
            TokenTree::Group(proc_macro2::Group::new(
                proc_macro2::Delimiter::None,
                expression,
            ))
        };
        let or = fragment(quote!(a || b));
        let nested = fragment(quote!(#or));
        let name = fragment(quote!(a));
        let branch = fragment(quote!(if a {
            b
        }));
        let body = parse_quote!({ #or == c; #nested == c; #name == c; #branch });
        assert_eq!(rewritten(body), "{(a||b)==c;(a||b)==c;a==c;(ifa{b})}");
    }

    #[test]
    fn an_expression_that_is_overlooked_is_an_error() {
        let mut body: Block = parse_quote!({
            let [x, 0..=9, ref y] = f::<{ g() }>([h(); { i() }], || j(), async { k() }) else {
                return S { l: m(), ..n() };
            };
        });
        assert_eq!(Expressions::count(&mut body), 14);
        assert!(trace(body).is_ok());
    }

    #[test]
    fn what_cannot_be_followed_is_an_error() {
        let expected = "`#[effects]` does not support `.await` in a guard; use an `if` within the \
                        arm instead";
        let guard = parse_quote!({
            match id {
                0 if load(id).await => {}
                _ => {}
            }
        });
        assert_eq!(message(guard), expected);

        let expected = "`#[effects]` does not support this kind of expression";
        let mut verbatim: Block = parse_quote!({});
        let unknown = Expr::Verbatim(quote!(load()));
        verbatim.stmts.push(Stmt::Expr(unknown, None));
        assert_eq!(message(verbatim), expected);
    }

    /// No program can show this. It limits the consequences of a mistake in the description.
    #[test]
    fn an_iteration_cannot_refer_to_variables_from_outside() {
        let body = parse_quote!({
            let first = load().await;
            let second = load().await;
            for _ in 0..3 {
                let own = load().await;
                if own.is_err() {
                    return second;
                }
            }
            first?;
            second
        });
        let (_, flow) = trace_outcomes(body).expect("a supported body");
        let checks = compact(&flow.checks);
        let (outside, others) = checks.split_once("__efekt_start=").expect("a loop");
        let (iteration, _) = others.split_once("::repeat(").expect("a whole loop");
        let mentions = |text: &str, number: usize| {
            ["success", "failure"].map(|side| text.contains(&format!("__efekt_{side}{number}")))
        };
        for number in [0, 1] {
            assert_eq!(mentions(outside, number), [true; 2]);
            assert_eq!(mentions(iteration, number), [false; 2]);
        }
        assert_eq!(mentions(iteration, 2), [true; 2]);
    }
}
