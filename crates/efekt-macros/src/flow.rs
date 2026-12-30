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
//! order the parts of an expression are evaluated. [`Expressions`] finds all expressions without that
//! knowledge, so that an expression that the tracer overlooks is an error as well.

use proc_macro2::{Span, TokenStream, TokenTree};
use quote::{ToTokens, quote, quote_spanned};
use syn::ext::IdentExt;
use syn::punctuated::Punctuated;
use syn::visit_mut::{self, VisitMut};
use syn::{
    AngleBracketedGenericArguments, Arm, Attribute, BinOp, Block, Error, Expr, ExprBinary,
    ExprBreak, ExprConst, ExprGroup, ExprMatch, ExprParen, Ident, Item, Lifetime, Local, LocalInit,
    Macro, Pat, PatGuard, Stmt, StmtMacro, Type, parse_quote, parse_quote_spanned,
};

use crate::grade::Grade;
use crate::{capture, invocation, names};

/// What the generated code needs in addition to the body.
pub struct Flow {
    /// The declarations of the slots.
    pub slots: TokenStream,
    /// The statements that describe the control flow.
    pub checks: TokenStream,
}

impl Flow {
    /// Lets a body record its operations, and describes when it performs them.
    pub fn trace(body: &mut Block, contract: &Grade) -> syn::Result<Self> {
        Parenthesize.visit_block_mut(body);
        let expected = Expressions::count(body);
        let mut tracer = Tracer::default();
        let end = end_of(body);
        tracer.block(body);
        tracer.can_end(end);
        if tracer.error.is_none() && tracer.expressions != expected {
            let message = "this function contains an expression whose effects cannot be tracked";
            tracer.report(Error::new(Span::call_site(), message));
        }
        match tracer.error {
            Some(error) => Err(error),
            None => Ok(Self {
                slots: tracer.slots,
                checks: {
                    let state = state(Span::call_site());
                    let checks = tracer.checks;
                    quote!(let #state = ::efekt::__private::start::<#contract>(); #checks)
                },
            }),
        }
    }
}

/// The variable that holds the current state.
fn state(span: Span) -> Ident {
    names::variable("state", span)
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

    /// Calls one of the functions in `efekt::__private` with borrowed variables.
    ///
    /// If the call does not compile, the message refers to this place, as if the user had written
    /// the call there. For that, the arguments need spans without hygiene, so they get names of their
    /// own that nothing else can refer to.
    fn call(self, function: &str, variables: &[&Ident]) -> TokenStream {
        let function = Ident::new(function, self.last);
        let function = quote_spanned!(self.last=> ::efekt::__private::#function);
        let names = (0..variables.len()).map(|index| {
            let mut name = names::variable(&format!("argument{index}"), Span::call_site());
            name.set_span(self.last);
            name
        });
        let names: Vec<_> = names.collect();
        let arguments = names.iter().map(|name| {
            let borrow = quote_spanned!(self.first=> &);
            quote!(#borrow #name)
        });
        quote_spanned! {self.last=>
            match (#(#variables,)*) {
                (#(#names,)*) => #function(#(#arguments),*),
            }
        }
    }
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

/// An operation or a `break`, with the conditions under which it is compiled.
#[derive(Clone)]
struct Slot {
    name: Ident,
    place: Place,
    conditions: Vec<Attribute>,
}

/// A label that a `break` can refer to.
struct Label {
    name: Lifetime,
    /// Every `break` that leaves the block, or nothing if the label belongs to a loop.
    breaks: Option<Vec<Slot>>,
}

/// What a macro is used for.
enum Usage {
    Statement,
    Value,
}

#[derive(Default)]
struct Tracer {
    slots: TokenStream,
    /// The number of slots.
    count: usize,
    /// The statements that describe the current scope.
    checks: TokenStream,
    /// The `#[cfg]` attributes that apply to the current expression.
    conditions: Vec<Attribute>,
    /// The number of `conditions` that already apply to the current scope.
    inherited: usize,
    /// The operations in the current loop, including those of its inner loops.
    repeated: Option<Vec<Slot>>,
    labels: Vec<Label>,
    /// The number of expressions that have been described.
    expressions: usize,
    /// The number of places so far where an effect can occur or the control flow can change.
    events: usize,
    /// The number of operations so far.
    awaits: usize,
    error: Option<Error>,
}

impl Tracer {
    fn report(&mut self, error: Error) {
        match &mut self.error {
            Some(errors) => errors.combine(error),
            none => *none = Some(error),
        }
    }

    fn unsupported(&mut self, tokens: &impl ToTokens, message: &str) {
        self.report(Error::new_spanned(tokens, message));
    }

    /// Adds a statement to the description of the current scope.
    fn emit(&mut self, statement: &TokenStream) {
        let conditions = &self.conditions[self.inherited..];
        self.checks.extend(quote!(#(#conditions)* #statement));
    }

    /// Describes a part that is not necessarily executed.
    fn scope(&mut self, describe: impl FnOnce(&mut Self)) -> TokenStream {
        let outer = std::mem::take(&mut self.checks);
        let inherited = std::mem::replace(&mut self.inherited, self.conditions.len());
        describe(self);
        self.inherited = inherited;
        std::mem::replace(&mut self.checks, outer)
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

    fn slot(&mut self, place: Place) -> Slot {
        self.events += 1;
        let name = names::variable(&format!("slot{}", self.count), Span::call_site());
        self.count += 1;
        let conditions = self.conditions.clone();
        self.slots.extend(quote! {
            #(#conditions)*
            let #name = ::efekt::__private::Slot::NEW;
        });
        Slot {
            name,
            place,
            conditions,
        }
    }

    /// Requires that the function can end in the current state.
    fn can_end(&mut self, place: Place) {
        self.events += 1;
        let check = place.call("can_end", &[&state(Span::call_site())]);
        self.emit(&quote!(#check;));
    }

    /// Marks the code that follows as not executed.
    fn diverge(&mut self) {
        self.events += 1;
        let state = state(Span::call_site());
        self.emit(&quote!(let #state = ::efekt::__private::unreachable();));
    }

    /// Joins the current state with the state of a part that is not necessarily executed.
    fn optional(&mut self, describe: impl FnOnce(&mut Self)) {
        let checks = self.scope(describe);
        let state = state(Span::call_site());
        self.emit(&quote! {
            let #state = ::efekt::__private::either(&#state, &{ #checks #state });
        });
    }

    /// Adds an operation to the current state, and compares the result with the budget.
    fn perform(&mut self, function: &str, operation: &Slot) {
        let Slot {
            name,
            place,
            conditions,
        } = operation;
        let state = state(Span::call_site());
        let next = place.call(function, &[&state, name]);
        let check = place.call("within_budget", &[&state, name]);
        self.emit(&quote! {
            #(#conditions)*
            let #state = #next;
            #(#conditions)*
            #check;
        });
    }

    /// Describes a loop.
    ///
    /// Its operations are added before its body, so that the state is right wherever the body leaves
    /// the loop. Loops within a loop have nothing to add to that.
    fn repeat(&mut self, label: Option<&syn::Label>, describe: impl FnOnce(&mut Self)) {
        let is_outermost = self.repeated.is_none();
        self.repeated.get_or_insert_default();
        self.labels.extend(label.map(|label| Label {
            name: label.name.clone(),
            breaks: None,
        }));
        let checks = self.scope(describe);
        if label.is_some() {
            self.labels.pop();
        }
        if is_outermost {
            for operation in self.repeated.take().unwrap_or_default() {
                self.perform("repeated", &operation);
            }
        }
        self.emit(&quote!({ #checks }));
    }

    fn block(&mut self, block: &mut Block) {
        let last = block.stmts.len().saturating_sub(1);
        for (index, statement) in block.stmts.iter_mut().enumerate() {
            self.statement(statement, index == last);
        }
    }

    fn statement(&mut self, statement: &mut Stmt, is_last: bool) {
        match statement {
            Stmt::Local(local) => {
                let attributes = local.attrs.clone();
                self.with_conditions(&attributes, |tracer| tracer.local(local));
            }
            Stmt::Expr(expression, _) => self.expression(expression),
            Stmt::Macro(StmtMacro {
                attrs,
                mac,
                semi_token,
            }) => {
                let usage = if is_last && semi_token.is_none() {
                    Usage::Value
                } else {
                    Usage::Statement
                };
                let mut contained = None;
                self.with_conditions(&*attrs, |tracer| {
                    contained = Some(tracer.contain(mac, &usage));
                });
                let semicolon = match usage {
                    Usage::Statement => Some(semi_token.unwrap_or_default()),
                    Usage::Value => None,
                };
                let expression = parse_quote!(#(#attrs)* { #contained });
                *statement = Stmt::Expr(expression, semicolon);
            }
            Stmt::Item(_) => {}
        }
    }

    fn local(&mut self, local: &mut Local) {
        let Local { pat, init, .. } = local;
        if let Some(LocalInit { expr, diverge, .. }) = init {
            self.expression(expr);
            if let Some((_, alternative)) = diverge {
                let checks = self.scope(|tracer| tracer.expression(alternative));
                self.emit(&quote!({ #checks }));
            }
        }
        self.pattern(pat);
    }

    fn expressions<'a>(&mut self, expressions: impl IntoIterator<Item = &'a mut Expr>) {
        for expression in expressions {
            self.expression(expression);
        }
    }

    fn expression(&mut self, expression: &mut Expr) {
        self.expressions += 1;
        let attributes = attributes(expression).to_vec();
        self.with_conditions(&attributes, |tracer| tracer.evaluate(expression));
    }

    /// Describes an expression, in the order in which its parts are evaluated.
    fn evaluate(&mut self, expression: &mut Expr) {
        match expression {
            Expr::Await(operation) => {
                self.expression(&mut operation.base);
                let slot = self.slot(Place::of(operation));
                let name = &slot.name;
                let base = &operation.base;
                let span = Place::of(base).first.resolved_at(Span::call_site());
                *operation.base =
                    parse_quote_spanned!(span=> ::efekt::__private::recorded(#base, #name));
                self.awaits += 1;
                match &mut self.repeated {
                    Some(repeated) => repeated.push(slot),
                    None => self.perform("after", &slot),
                }
            }
            Expr::Binary(operation) => self.binary(operation),
            Expr::Block(block) => match &block.label {
                Some(label) => {
                    let name = label.name.clone();
                    self.labeled_block(name, &mut block.block);
                }
                None => self.block(&mut block.block),
            },
            Expr::Break(jump) => self.leave(jump),
            Expr::Continue(_) => self.diverge(),
            Expr::ForLoop(iteration) => {
                self.expression(&mut iteration.expr);
                self.repeat(iteration.label.as_ref(), |tracer| {
                    tracer.pattern(&mut iteration.pat);
                    tracer.block(&mut iteration.body);
                });
            }
            Expr::If(branch) => {
                self.expression(&mut branch.cond);
                let then = self.scope(|tracer| tracer.block(&mut branch.then_branch));
                let otherwise = self.scope(|tracer| {
                    if let Some((_, otherwise)) = &mut branch.else_branch {
                        tracer.expression(otherwise);
                    }
                });
                let state = state(Span::call_site());
                self.emit(&quote! {
                    let #state = ::efekt::__private::either(
                        &{ #then #state },
                        &{ #otherwise #state },
                    );
                });
            }
            Expr::Let(condition) => {
                self.expression(&mut condition.expr);
                self.pattern(&mut condition.pat);
            }
            Expr::Loop(iteration) => self.repeat(iteration.label.as_ref(), |tracer| {
                tracer.block(&mut iteration.body);
            }),
            Expr::Macro(invocation) => {
                let attributes = &invocation.attrs;
                let contained = self.contain(&invocation.mac, &Usage::Value);
                *expression = if attributes.is_empty() {
                    contained
                } else {
                    parse_quote!(#(#attributes)* { #contained })
                };
            }
            Expr::Match(selection) => self.selection(selection),
            Expr::Return(exit) => {
                self.expressions(exit.expr.as_deref_mut());
                self.can_end(Place::at(exit.return_token.span));
                self.diverge();
            }
            Expr::Try(exit) => {
                self.expression(&mut exit.expr);
                self.can_end(Place::at(exit.question_token.span));
            }
            Expr::Unsafe(block) => self.block(&mut block.block),
            Expr::While(iteration) => self.repeat(iteration.label.as_ref(), |tracer| {
                tracer.expression(&mut iteration.cond);
                tracer.block(&mut iteration.body);
            }),
            _ => self.operands(expression),
        }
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
            Expr::Index(index) => {
                self.expression(&mut index.expr);
                self.expression(&mut index.index);
            }
            Expr::MethodCall(call) => {
                self.expression(&mut call.receiver);
                self.expressions(&mut call.args);
            }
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
                    self.with_conditions(&attributes, |tracer| tracer.expression(&mut field.expr));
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
                self.expression(left);
                self.optional(|tracer| tracer.expression(right));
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
    /// Only the types tell which one it is. The order does not matter if nothing happens in one of
    /// the operands.
    fn compound_assignment(&mut self, left: &mut Expr, operator: &BinOp, right: &mut Expr) {
        let before = self.events;
        self.expression(left);
        let between = self.events;
        self.expression(right);
        if before != between && between != self.events {
            let message = "cannot establish the order of effects in this compound assignment, \
                           because the types decide which operand is evaluated first; evaluate the \
                           operands in separate statements";
            self.unsupported(operator, message);
        }
    }

    fn selection(&mut self, selection: &mut ExprMatch) {
        self.expression(&mut selection.expr);
        let joined = names::variable("joined", Span::call_site());
        let state = state(Span::call_site());
        let arms = self.scope(|tracer| {
            tracer.emit(&quote!(let #joined = ::efekt::__private::unreachable();));
            for Arm {
                attrs, pat, body, ..
            } in &mut selection.arms
            {
                tracer.with_conditions(&*attrs, |tracer| {
                    let checks = tracer.scope(|tracer| {
                        tracer.pattern(pat);
                        tracer.expression(body);
                    });
                    tracer.emit(&quote! {
                        let #joined = ::efekt::__private::either(&#joined, &{ #checks #state });
                    });
                });
            }
        });
        self.emit(&quote!(let #state = { #arms #joined };));
    }

    /// Describes the guards in a pattern.
    ///
    /// A guard can be evaluated any number of times, once for each alternative that matches, so it
    /// cannot perform an operation.
    fn pattern(&mut self, pattern: &mut Pat) {
        let mut guards = Guards(Vec::new());
        guards.visit_pat_mut(pattern);
        for guard in guards.0 {
            let checks = self.scope(|tracer| {
                let awaits = tracer.awaits;
                let original = guard.clone();
                tracer.expression(guard);
                if tracer.awaits != awaits {
                    let message = "`#[effects]` does not support `.await` in a guard; use an `if` \
                                   within the arm instead";
                    tracer.unsupported(&original, message);
                }
            });
            self.emit(&quote!({ #checks }));
        }
    }

    fn labeled_block(&mut self, name: Lifetime, block: &mut Block) {
        self.labels.push(Label {
            name,
            breaks: Some(Vec::new()),
        });
        let checks = self.scope(|tracer| tracer.block(block));
        let state = state(Span::call_site());
        self.emit(&quote!(let #state = { #checks #state };));
        let breaks = self.labels.pop().and_then(|label| label.breaks);
        for jump in breaks.into_iter().flatten() {
            let Slot {
                name, conditions, ..
            } = jump;
            self.emit(&quote! {
                #(#conditions)*
                let #state = ::efekt::__private::either(
                    &#state,
                    &::efekt::__private::arrive(&#name),
                );
            });
        }
    }

    /// Describes a `break`, which matters only if it leaves a block that is not a loop.
    ///
    /// Several blocks around the `break` can have a label with this name. The innermost one is the
    /// target, unless one of the names comes from a macro. Names do not tell where they come from, so
    /// each of these blocks counts as a target.
    fn leave(&mut self, jump: &mut ExprBreak) {
        self.expressions(jump.expr.as_deref_mut());
        if let Some(name) = &jump.label {
            let slot = self.slot(Place::at(name.span()));
            let mut is_known = false;
            for label in &mut self.labels {
                if label.name.ident.unraw() == name.ident.unraw() {
                    is_known = true;
                    if let Some(breaks) = &mut label.breaks {
                        breaks.push(slot.clone());
                    }
                }
            }
            if !is_known {
                self.unsupported(name, "`#[effects]` cannot find the label of this `break`");
            }
            let slot = &slot.name;
            let state = state(Span::call_site());
            self.emit(&quote!(::efekt::__private::leave(&#state, &#slot);));
        }
        self.diverge();
    }

    /// Keeps a macro from changing the control flow without being noticed.
    ///
    /// Only the compiler knows what a macro expands to. Within a closure that returns a type of its
    /// own, a hidden `return`, `?`, `break` or `.await` does not compile.
    fn contain(&mut self, invocation: &Macro, usage: &Usage) -> Expr {
        let is_standard = invocation::is_known(&invocation.path);
        if let Some(token) = find_jump(invocation.tokens.clone(), is_standard) {
            let message = "`#[effects]` cannot track this within a macro; bind the result to a \
                           variable before the macro";
            self.unsupported(&token, message);
        }
        if invocation::is_standard(&invocation.path, &invocation::DIVERGING) {
            self.diverge();
            return parse_quote! {
                match (|| -> ::core::convert::Infallible { #invocation })() {}
            };
        }
        match usage {
            Usage::Statement => parse_quote! {
                (|| -> ::efekt::__private::Contained<()> {
                    #invocation;
                    ::efekt::__private::Contained(())
                })()
            },
            Usage::Value => parse_quote! {
                (|| -> ::efekt::__private::Contained<_> {
                    ::efekt::__private::Contained(#invocation)
                })().0
            },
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

    fn trace(mut body: Block) -> syn::Result<(Block, Flow)> {
        let contract = Grade::take_contract(&mut vec![parse_quote!(#[effects()])])?;
        let flow = Flow::trace(&mut body, &contract.expect("a contract"))?;
        Ok((body, flow))
    }

    /// Returns the functions that the checks call, in the order in which they appear.
    fn calls(body: Block) -> Vec<String> {
        let (_, flow) = trace(body).expect("a supported body");
        let checks = compact(flow.checks);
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
        assert_eq!(compact(flow.slots).matches("Slot::NEW").count(), 2);
    }

    #[test]
    fn a_state_is_checked_after_each_operation_and_at_each_exit() {
        let expected = ["start", "after", "within_budget", "can_end"];
        assert_eq!(calls(parse_quote!({ load().await })), expected);
        let expected = [
            "start",
            "after",
            "within_budget",
            "can_end",
            "can_end",
            "unreachable",
            "can_end",
        ];
        assert_eq!(
            calls(parse_quote!({
                return load().await?;
            })),
            expected
        );
    }

    #[test]
    fn loops_repeat_all_of_their_operations_before_their_exits() {
        let body = parse_quote!({
            for id in ids {
                while more() {
                    load(id).await?;
                }
            }
        });
        let expected = ["start", "repeated", "within_budget", "can_end", "can_end"];
        assert_eq!(calls(body), expected);
    }

    #[test]
    fn a_macro_cannot_change_the_control_flow() {
        assert_eq!(
            rewritten(parse_quote!({
                log!("text");
                vec![1]
            })),
            "{{(||->Contained<()>{log!(\"text\");Contained(())})()};\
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
    fn the_order_of_a_compound_assignment_matters_if_something_happens_in_both_operands() {
        let expected = "cannot establish the order of effects in this compound assignment, because \
                        the types decide which operand is evaluated first; evaluate the operands \
                        in separate statements";
        let events: [Expr; 7] = [
            parse_quote!(load().await),
            parse_quote!(load()?),
            parse_quote!(return load()),
            parse_quote!({ break 'block }),
            parse_quote!(if skip { continue } else { 0 }),
            parse_quote!(panic!()),
            parse_quote!(match id {
                _ if load()? => 1,
                _ => 2,
            }),
        ];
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
        for operator in operators {
            for left in &events {
                for right in &events {
                    let assignment = quote!(a[#left] #operator #right;);
                    let body = parse_quote!({ 'block: { #assignment } });
                    assert_eq!(message(body), expected, "{assignment}");
                }
                let _ = calls(parse_quote!({ 'block: { a[#left] #operator f(1); } }));
                let _ = calls(parse_quote!({ 'block: { a[f(1)] #operator #left; } }));
            }
        }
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
            1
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
}
