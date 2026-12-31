//! Follows a `Result` to the place that tells its outcomes apart.
//!
//! An operation has a grade for each outcome. So whoever knows that it has succeeded also knows more
//! about its effects. [`Tracer::result`] walks to the expressions that a `Result` can come from, and
//! describes for each of them what follows a success and what follows an error.
//!
//! Only three kinds of expressions tell their outcome: an operation, whose grade has both, and the
//! constructors `Ok(..)` and `Err(..)`. Everything else can have either outcome.
//!
//! A macro sees names, but not what they refer to. So whoever relies on a name adds a [`Proofs`] entry,
//! which does not compile if the name refers to something else.

use proc_macro2::{Span, TokenStream};
use quote::{ToTokens, quote, quote_spanned};
use syn::ext::IdentExt;
use syn::{
    Attribute, Block, Expr, ExprCall, ExprMethodCall, ExprPath, Ident, Pat, PatGuard, Path,
    PathArguments, Stmt, parse_quote,
};

use super::steps::{Condition, Ending, Extent, Jump, Kind, Reach, Step, Steps};
use super::{Guards, Place, Tracer, attributes};
use crate::names;

/// What happens with a `Result`.
#[derive(Clone, Copy)]
pub enum Sink {
    /// The function returns it.
    Return,
    /// A `?` returns the error, and the function continues with the value.
    Propagate(Place),
    /// The function continues in one of two scopes.
    Branch { success: usize, failure: usize },
}

/// What has to be true about the names in a block.
#[derive(Default)]
pub struct Proofs {
    known: Vec<String>,
    checks: TokenStream,
}

impl Proofs {
    fn add(&mut self, key: String, conditions: &[Attribute], check: &TokenStream) {
        if conditions.is_empty() {
            if self.known.contains(&key) {
                return;
            }
            self.known.push(key);
        }
        self.checks.extend(quote!(#(#conditions)* { #check }));
    }

    /// Adds the checks to the block, where the names refer to the same things as in its statements.
    pub fn insert(self, block: &mut Block) {
        let Self { checks, .. } = self;
        if !checks.is_empty() {
            let checks: Stmt = parse_quote! {
                #[allow(clippy::all, clippy::pedantic, clippy::restriction, unreachable_code, unused)]
                const _: () = { #checks };
            };
            block.stmts.insert(0, checks);
        }
    }
}

/// The outcome of a path with the name of a variant of `Result`.
fn variant(path: &Path) -> Option<bool> {
    let mut segments = path.segments.iter().rev();
    let is_success = match &*segments.next()?.ident.unraw().to_string() {
        "Ok" => true,
        "Err" => false,
        _ => return None,
    };
    let is_plausible = segments
        .next()
        .is_none_or(|segment| segment.ident == "Result");
    is_plausible.then_some(is_success)
}

/// Whether a path is a variant of `Result` that is called with a value.
fn constructor(call: &ExprCall) -> Option<(&Path, bool)> {
    let Expr::Path(ExprPath {
        attrs,
        qself: None,
        path,
    }) = &*call.func
    else {
        return None;
    };
    let is_success = variant(path)?;
    (attrs.is_empty() && call.args.len() == 1).then_some((path, is_success))
}

/// Whether a method returns a `Result` with the same outcome as its receiver.
///
/// For a `Result` by value, its own methods come before those of any trait. For a reference, a method
/// of a trait comes first, which can have the same name and do anything.
fn keeps_outcome(call: &ExprMethodCall) -> bool {
    let methods = ["map", "map_err", "inspect", "inspect_err"];
    let name = call.method.unraw().to_string();
    let is_inert = |argument: &Expr| {
        matches!(argument, Expr::Closure(_) | Expr::Path(_)) && attributes(argument).is_empty()
    };
    methods.contains(&&*name) && call.args.iter().all(is_inert) && !can_be_reference(&call.receiver)
}

/// Whether the value of an expression that [`Tracer::result`] follows can be a reference.
fn can_be_reference(expression: &Expr) -> bool {
    let ends_with_reference = |block: &Block| match block.stmts.last() {
        Some(Stmt::Expr(last, None)) => can_be_reference(last),
        _ => false,
    };
    match expression {
        Expr::Block(block) => ends_with_reference(&block.block),
        Expr::Group(group) => can_be_reference(&group.expr),
        Expr::If(branch) => {
            let otherwise = branch.else_branch.as_ref();
            ends_with_reference(&branch.then_branch)
                || otherwise.is_some_and(|(_, otherwise)| can_be_reference(otherwise))
        }
        Expr::Match(selection) => {
            let mut arms = selection.arms.iter();
            arms.any(|arm| can_be_reference(&arm.body))
        }
        Expr::Paren(parentheses) => can_be_reference(&parentheses.expr),
        Expr::Reference(_) => true,
        Expr::Unsafe(block) => ends_with_reference(&block.block),
        _ => false,
    }
}

/// Whether [`Tracer::result`] might be able to tell the outcomes of an expression apart.
fn has_outcomes(expression: &Expr) -> bool {
    if !attributes(expression).is_empty() {
        return false;
    }
    let ends_with_outcomes = |block: &Block| match block.stmts.last() {
        Some(Stmt::Expr(last, None)) => has_outcomes(last),
        _ => false,
    };
    match expression {
        Expr::Await(_) => true,
        Expr::Block(block) => block.label.is_none() && ends_with_outcomes(&block.block),
        Expr::Call(call) => constructor(call).is_some(),
        Expr::Group(group) => has_outcomes(&group.expr),
        Expr::If(branch) => {
            let otherwise = branch.else_branch.as_ref();
            ends_with_outcomes(&branch.then_branch)
                || otherwise.is_some_and(|(_, otherwise)| has_outcomes(otherwise))
        }
        Expr::Match(selection) => selection.arms.iter().any(|arm| has_outcomes(&arm.body)),
        Expr::MethodCall(call) => keeps_outcome(call) && has_outcomes(&call.receiver),
        Expr::Paren(parentheses) => has_outcomes(&parentheses.expr),
        Expr::Reference(reference) => has_outcomes(&reference.expr),
        Expr::Unsafe(block) => ends_with_outcomes(&block.block),
        _ => false,
    }
}

/// What a pattern relies on to match every value of an outcome.
#[derive(Default)]
pub struct Reliance<'a> {
    paths: Vec<(&'a Path, bool)>,
    /// Names that are variables unless there is a constant with this name.
    variables: Vec<&'a Ident>,
}

/// Which outcomes a pattern matches.
fn reach<'a>(pattern: &'a Pat, reliance: &mut Reliance<'a>) -> Reach {
    match pattern {
        Pat::Guard(PatGuard { pat, .. }) => reach(pat, reliance).with(Reach::UNKNOWN, Extent::min),
        Pat::Ident(pattern) => match &pattern.subpat {
            Some((_, pattern)) => reach(pattern, reliance),
            None => Reach::UNKNOWN,
        },
        Pat::Or(alternatives) => {
            let cases = alternatives.cases.iter().map(|case| reach(case, reliance));
            cases.fold(Reach::NOTHING, |left, right| left.with(right, Extent::max))
        }
        Pat::Paren(pattern) => reach(&pattern.pat, reliance),
        Pat::Reference(pattern) => reach(&pattern.pat, reliance),
        Pat::TupleStruct(pattern) => {
            let Some(is_success) = variant(&pattern.path).filter(|_| pattern.qself.is_none())
            else {
                return Reach::UNKNOWN;
            };
            reliance.paths.push((&pattern.path, is_success));
            let mut variables = Vec::new();
            let is_complete = pattern
                .elems
                .iter()
                .all(|part| matches_all(part, &mut variables));
            let extent = if is_complete {
                reliance.variables.extend(variables);
                Extent::Everything
            } else {
                Extent::Something
            };
            if is_success {
                Reach {
                    success: extent,
                    ..Reach::NOTHING
                }
            } else {
                Reach {
                    failure: extent,
                    ..Reach::NOTHING
                }
            }
        }
        Pat::Wild(_) => Reach::EVERYTHING,
        _ => Reach::UNKNOWN,
    }
}

/// Whether a pattern matches every value, provided that the names in it are variables.
fn matches_all<'a>(pattern: &'a Pat, variables: &mut Vec<&'a Ident>) -> bool {
    match pattern {
        Pat::Ident(pattern) => {
            let name = pattern.ident.unraw().to_string();
            let is_variable = !name.starts_with(char::is_uppercase);
            if is_variable {
                variables.push(&pattern.ident);
            }
            is_variable && pattern.subpat.is_none()
        }
        Pat::Paren(pattern) => matches_all(&pattern.pat, variables),
        Pat::Reference(pattern) => matches_all(&pattern.pat, variables),
        Pat::Rest(_) | Pat::Wild(_) => true,
        Pat::Tuple(pattern) => pattern
            .elems
            .iter()
            .all(|part| matches_all(part, variables)),
        _ => false,
    }
}

/// Whether a pattern contains a guard, which can leave the function.
fn has_guard(pattern: &Pat) -> bool {
    let mut pattern = pattern.clone();
    let mut guards = Guards(Vec::new());
    guards.visit_pat_mut(&mut pattern);
    !guards.0.is_empty()
}

impl Tracer {
    /// Describes an expression whose value is a `Result`, and what happens with it.
    ///
    /// The caller describes what follows if the function continues.
    pub fn result(&mut self, expression: &mut Expr, sink: Sink) {
        if !attributes(expression).is_empty() {
            self.expression(expression);
            self.deliver(None, sink, Place::of(expression));
            return;
        }
        match expression {
            Expr::Await(operation) => {
                self.expressions += 1;
                let (slot, place) = self.operation(operation);
                let success = self.part(|tracer| tracer.deliver(Some(true), sink, place));
                let failure = self.part(|tracer| tracer.deliver(Some(false), sink, place));
                self.push(Kind::If(
                    Condition::Succeeds { slot, place },
                    success,
                    failure,
                ));
            }
            Expr::Block(block) if block.label.is_none() => {
                self.expressions += 1;
                self.tail(&mut block.block, sink);
            }
            Expr::Call(call) if self.is_by_outcome && constructor(call).is_some() => {
                self.expressions += 1;
                if let Some((path, is_success)) = constructor(call) {
                    self.prove_variant(&path.clone(), is_success);
                    let place = Place::of(call);
                    self.expression(&mut call.func);
                    self.expressions(&mut call.args);
                    self.deliver(Some(is_success), sink, place);
                }
            }
            Expr::Group(group) => {
                self.expressions += 1;
                self.result(&mut group.expr, sink);
            }
            Expr::If(branch) if branch.else_branch.is_some() => {
                self.expressions += 1;
                let condition = self.condition(&mut branch.cond);
                let then = self.part(|tracer| tracer.tail(&mut branch.then_branch, sink));
                let otherwise = self.part(|tracer| {
                    if let Some((_, otherwise)) = &mut branch.else_branch {
                        tracer.result(otherwise, sink);
                    }
                });
                self.branch(condition, then, otherwise);
            }
            Expr::Match(selection) => {
                self.expressions += 1;
                self.selection(selection, Some(sink));
            }
            Expr::MethodCall(call) if keeps_outcome(call) => {
                self.expressions += 1;
                self.expressions(&mut call.args);
                self.result(&mut call.receiver, sink);
            }
            Expr::Paren(parentheses) => {
                self.expressions += 1;
                self.result(&mut parentheses.expr, sink);
            }
            Expr::Reference(reference) => {
                self.expressions += 1;
                self.result(&mut reference.expr, sink);
            }
            Expr::Unsafe(block) => {
                self.expressions += 1;
                let is_unsafe = std::mem::replace(&mut self.is_unsafe, true);
                self.tail(&mut block.block, sink);
                self.is_unsafe = is_unsafe;
            }
            _ => {
                let place = Place::of(expression);
                self.expression(expression);
                self.deliver(None, sink, place);
            }
        }
    }

    /// Describes a block whose value is a `Result`, and what happens with it.
    pub fn tail(&mut self, block: &mut Block, sink: Sink) {
        let end = Place::at(block.brace_token.span.close());
        self.within_block(block, |tracer, statements| {
            if let Some((Stmt::Expr(last, None), others)) = statements.split_last_mut()
                && attributes(last).is_empty()
            {
                tracer.statements(others, false);
                tracer.result(last, sink);
            } else {
                tracer.statements(statements, true);
                tracer.deliver(None, sink, end);
            }
        });
    }

    /// Describes what happens with a `Result`, whose outcome might be known.
    fn deliver(&mut self, is_success: Option<bool>, sink: Sink, place: Place) {
        let ending = match is_success {
            Some(true) => Ending::Success,
            Some(false) => Ending::Failure,
            None => Ending::Either,
        };
        match (sink, ending) {
            (Sink::Return, _) => {
                self.push(Kind::CanEnd(ending, place));
                self.push(Kind::Diverge);
            }
            (Sink::Propagate(_), Ending::Success) => {}
            (Sink::Propagate(place), Ending::Failure) => {
                self.push(Kind::CanEnd(Ending::Failure, place));
                self.push(Kind::Diverge);
            }
            (Sink::Propagate(place), Ending::Either) => {
                self.push(Kind::CanEnd(Ending::Failure, place));
            }
            (Sink::Branch { success, failure }, _) => {
                let targets = [(success, Ending::Failure), (failure, Ending::Success)];
                for (scope, other) in targets {
                    if ending != other {
                        self.push(Kind::Jump(Jump {
                            scopes: vec![scope],
                            is_continue: false,
                            conditions: self.conditions.clone(),
                        }));
                    }
                }
                self.push(Kind::Diverge);
            }
        }
    }

    /// Describes a `Result` whose outcome decides what follows.
    fn outcome(&mut self, expression: &mut Expr) -> Condition {
        let (success, failure) = (self.scope_count, self.scope_count + 1);
        self.scope_count += 2;
        let sink = Sink::Branch { success, failure };
        let mut steps = self.part(|tracer| tracer.result(expression, sink));
        let condition = match steps.last() {
            Some(Step {
                conditions,
                kind: Kind::If(condition, then, otherwise),
            }) if conditions.is_empty()
                && leads_to(then, success)
                && leads_to(otherwise, failure) =>
            {
                condition.clone()
            }
            _ => {
                return Condition::Outcome {
                    success,
                    failure,
                    steps,
                };
            }
        };
        steps.pop();
        Condition::After(steps, Box::new(condition))
    }

    /// Describes whether a pattern matches, if that depends on the outcome of an operation.
    ///
    /// Returns nothing without describing anything if it does not.
    pub fn match_outcome(&mut self, pattern: &Pat, value: &mut Expr) -> Option<Condition> {
        if !self.is_by_outcome || has_guard(pattern) || !has_outcomes(value) {
            return None;
        }
        let mut reliance = Reliance::default();
        let reach = reach(pattern, &mut reliance);
        if reach.has_both() {
            return None;
        }
        self.prove(&reliance);
        self.prove_variables(&reliance);
        let condition = self.outcome(value);
        Some(Condition::Matches(Box::new(condition), reach))
    }

    /// Describes the outcome that decides between patterns, and which outcomes lead to each of them.
    ///
    /// Returns nothing without describing anything if they do not depend on the outcome.
    pub fn select_outcome<'a>(
        &mut self,
        patterns: impl Iterator<Item = (&'a Pat, bool)>,
        value: &mut Expr,
    ) -> Option<(Condition, Vec<Reach>)> {
        if !self.is_by_outcome || !has_outcomes(value) {
            return None;
        }
        let mut reliance = Reliance::default();
        let mut previous = Reach::NOTHING;
        let mut is_excluded = false;
        let reaches = patterns.map(|(pattern, is_conditional)| {
            let mut reach = reach(pattern, &mut reliance);
            let outcomes = [
                (&mut reach.success, previous.success),
                (&mut reach.failure, previous.failure),
            ];
            for (extent, previous) in outcomes {
                if previous == Extent::Everything && *extent != Extent::Nothing {
                    *extent = Extent::Nothing;
                    is_excluded = true;
                }
            }
            if !is_conditional {
                previous = previous.with(reach, Extent::max);
            }
            reach
        });
        let reaches: Vec<_> = reaches.collect();
        if reaches.iter().all(|reach| reach.has_both()) {
            return None;
        }
        self.prove(&reliance);
        if is_excluded {
            self.prove_variables(&reliance);
        }
        Some((self.outcome(value), reaches))
    }

    fn prove(&mut self, reliance: &Reliance) {
        for (path, is_success) in &reliance.paths {
            self.prove_variant(path, *is_success);
        }
    }

    /// Requires that names in a pattern are variables, and not constants.
    fn prove_variables(&mut self, reliance: &Reliance) {
        for name in &reliance.variables {
            let key = name.to_string();
            let check = quote!(let #name @ _ = (););
            self.proofs.add(key, &self.conditions, &check);
        }
    }

    /// Requires that a path is a variant of `Result`.
    ///
    /// The path can lead through an alias that determines the type of the error, so that type is left
    /// open. No such value can be created, but the other variant is enough to tell both apart.
    fn prove_variant(&mut self, path: &Path, is_success: bool) {
        let mut path = path.clone();
        for segment in &mut path.segments {
            segment.arguments = PathArguments::None;
        }
        let span = Place::of(&path).last;
        let name = path.to_token_stream().to_string().replace(' ', "");
        let message = format!("`{name}` is not the variant of `core::result::Result` here");
        let is_other = (!is_success).then(|| quote!(!));
        let [value, is_variant] =
            ["value", "is_variant"].map(|name| names::variable(name, Span::call_site()));
        let assertion = quote_spanned!(span=> ::core::assert!(#is_variant, #message));
        let check = quote! {
            let #value = match () {
                () if false => ::core::result::Result::Err(loop {}),
                () => ::core::result::Result::Ok(()),
            };
            let #is_variant = #is_other ::core::matches!(#value, #path(_));
            ::core::mem::forget(#value);
            #assertion;
        };
        self.proofs.add(name, &self.conditions, &check);
    }
}

/// Whether nothing happens but a jump to this scope.
fn leads_to(steps: &Steps, scope: usize) -> bool {
    matches!(
        &**steps,
        [Step { conditions: first, kind: Kind::Jump(jump) }, Step { conditions: second, kind: Kind::Diverge }]
            if jump.scopes == [scope] && first.is_empty() && second.is_empty()
    )
}
