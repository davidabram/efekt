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

use proc_macro2::{Literal, Span, TokenStream};
use quote::{ToTokens, quote, quote_spanned};
use syn::ext::IdentExt;
use syn::{
    Attribute, Block, Expr, ExprCall, ExprIf, ExprMethodCall, ExprPath, Ident, Pat, PatGuard, Path,
    PathArguments, Stmt, parse_quote,
};

use super::bindings::{self, Matches, Reliance as Evidence, Stored};
use super::slices::Named;
use super::steps::{Condition, Ending, Extent, Jump, Kind, Reach, Step, Steps};
use super::{Guards, Interest, Place, Tracer, attributes};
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
    /// A variable holds it. The number identifies the result.
    Store(usize),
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

    /// Requires that no item of the block has one of these names, which would hide the variable.
    pub fn prove<'a>(
        &mut self,
        conditions: &[Attribute],
        names: impl IntoIterator<Item = &'a Ident>,
    ) {
        for name in names {
            self.add(name.to_string(), conditions, &quote!(let #name @ _ = ();));
        }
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
    variant_of("Result", ["Ok", "Err"], path)
}

/// Whether a path has the name of the first variant of a type, or that of the second one.
fn variant_of(ty: &str, variants: [&str; 2], path: &Path) -> Option<bool> {
    let mut segments = path.segments.iter().rev();
    let name = segments.next()?.ident.unraw().to_string();
    let variant = variants.iter().position(|variant| *variant == name)?;
    let is_plausible = segments.next().is_none_or(|segment| segment.ident == ty);
    is_plausible.then_some(variant == 0)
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

/// What can be said about the value of an expression before anything is described.
#[derive(Clone, Copy, Default)]
pub struct Preview {
    /// Whether [`Tracer::result`] might be able to tell its outcomes apart.
    pub has_outcomes: bool,
    /// Whether it can be a reference.
    pub is_reference: bool,
    /// Whether it can be a reference that allows to change the result.
    pub is_exclusive: bool,
}

impl Preview {
    /// The preview of a value that is one of these.
    fn any(previews: impl IntoIterator<Item = Self>) -> Self {
        let previews = previews.into_iter();
        previews.fold(Self::default(), |all, preview| Self {
            has_outcomes: all.has_outcomes || preview.has_outcomes,
            is_reference: all.is_reference || preview.is_reference,
            is_exclusive: all.is_exclusive || preview.is_exclusive,
        })
    }
}

/// What a pattern relies on to match every value of an outcome.
#[derive(Default)]
pub struct Reliance<'a> {
    /// Whether the value is an `Option`, and not a `Result`.
    is_optional: bool,
    paths: Vec<(Path, bool)>,
    /// Names that are variables unless there is a constant with this name.
    variables: Vec<&'a Ident>,
}

impl Reliance<'_> {
    fn variant(&self, path: &Path) -> Option<bool> {
        if self.is_optional {
            variant_of("Option", ["Some", "None"], path)
        } else {
            variant(path)
        }
    }

    /// Which outcomes a pattern without fields matches. It can be `None`.
    fn nothing(&mut self, path: &Path) -> Reach {
        if !self.is_optional || self.variant(path) != Some(false) {
            return Reach::UNKNOWN;
        }
        self.paths.push((path.clone(), false));
        Reach {
            failure: Extent::Everything,
            ..Reach::NOTHING
        }
    }
}

/// Which outcomes a pattern matches.
fn reach<'a>(pattern: &'a Pat, reliance: &mut Reliance<'a>) -> Reach {
    match pattern {
        Pat::Guard(PatGuard { pat, .. }) => reach(pat, reliance).with(Reach::UNKNOWN, Extent::min),
        Pat::Ident(pattern) => match &pattern.subpat {
            Some((_, pattern)) => reach(pattern, reliance),
            None if pattern.by_ref.is_none() && pattern.mutability.is_none() => {
                reliance.nothing(&pattern.ident.clone().into())
            }
            None => Reach::UNKNOWN,
        },
        Pat::Path(pattern) if pattern.qself.is_none() => reliance.nothing(&pattern.path),
        Pat::Or(alternatives) => {
            let cases = alternatives.cases.iter().map(|case| reach(case, reliance));
            cases.fold(Reach::NOTHING, |left, right| left.with(right, Extent::max))
        }
        Pat::Paren(pattern) => reach(&pattern.pat, reliance),
        Pat::Reference(pattern) => reach(&pattern.pat, reliance),
        Pat::TupleStruct(pattern) => {
            let variant = reliance.variant(&pattern.path);
            let Some(is_success) = variant.filter(|_| pattern.qself.is_none()) else {
                return Reach::UNKNOWN;
            };
            reliance.paths.push((pattern.path.clone(), is_success));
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
pub fn matches_all<'a>(pattern: &'a Pat, variables: &mut Vec<&'a Ident>) -> bool {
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
pub fn has_guard(pattern: &Pat) -> bool {
    let mut pattern = pattern.clone();
    let mut guards = Guards(Vec::new());
    guards.visit_pat_mut(&mut pattern);
    !guards.0.is_empty()
}

impl Tracer {
    /// Whether a method returns a `Result` with the same outcome as its receiver.
    ///
    /// For a `Result` by value, the methods that take it come before those of any trait. For a
    /// reference, a method of a trait comes first, which can have the same name and do anything.
    fn keeps_outcome(&mut self, call: &ExprMethodCall) -> bool {
        let methods = ["map", "map_err", "inspect", "inspect_err"];
        let name = call.method.unraw().to_string();
        let is_inert = |argument: &Expr| {
            matches!(argument, Expr::Closure(_) | Expr::Path(_)) && attributes(argument).is_empty()
        };
        let is_variable = self.bindings.find(&call.receiver).is_some();
        let is_provable = self.provable(&call.receiver).is_some();
        if name == "as_ref" {
            return call.args.is_empty() && is_provable;
        }
        methods.contains(&&*name)
            && is_variable == is_provable
            && call.args.iter().all(is_inert)
            && !self.preview(&call.receiver).is_reference
    }

    /// Whether it matters that a call creates a success or an error.
    ///
    /// If it does not, nothing should rely on the name.
    fn is_constructor(&self, call: &ExprCall, sink: Sink) -> bool {
        let is_relevant = self.interest == Interest::Contract || !matches!(sink, Sink::Return);
        is_relevant && constructor(call).is_some()
    }

    /// Whether [`result`](Self::result) might be able to tell the outcomes of an expression apart.
    fn has_outcomes(&mut self, expression: &Expr) -> bool {
        self.preview(expression).has_outcomes
    }

    /// Looks at what [`result`](Self::result) is going to follow.
    pub fn preview(&mut self, expression: &Expr) -> Preview {
        if !attributes(expression).is_empty() {
            return Preview::default();
        }
        if let Some(stored) = self.bindings.find(expression) {
            return Preview {
                has_outcomes: true,
                is_reference: stored.is_reference,
                is_exclusive: false,
            };
        }
        let known = |has_outcomes| Preview {
            has_outcomes,
            ..Preview::default()
        };
        match expression {
            Expr::Await(_) => known(true),
            Expr::Block(block) if block.label.is_none() => self.preview_block(&block.block),
            Expr::Call(call) => known(constructor(call).is_some()),
            Expr::Group(group) => self.preview(&group.expr),
            Expr::If(branch) => {
                let Some((_, otherwise)) = &branch.else_branch else {
                    return Preview::default();
                };
                let then = self.with_names(|tracer| {
                    tracer.preview_names(&branch.cond);
                    tracer.preview_block(&branch.then_branch)
                });
                Preview::any([then, self.preview(otherwise)])
            }
            Expr::Match(selection) => {
                let value = self.bindings.find(&selection.expr);
                let arms = selection.arms.iter().map(|arm| {
                    self.with_names(|tracer| {
                        tracer.bindings.introduce(&mut arm.pat.clone(), value);
                        tracer.preview(&arm.body)
                    })
                });
                Preview::any(arms)
            }
            Expr::MethodCall(call) => {
                known(self.keeps_outcome(call) && self.has_outcomes(&call.receiver))
            }
            Expr::Paren(parentheses) => self.preview(&parentheses.expr),
            Expr::Reference(reference) => {
                let value = self.preview(&reference.expr);
                Preview {
                    is_reference: true,
                    is_exclusive: value.is_exclusive || reference.mutability.is_some(),
                    ..value
                }
            }
            Expr::Unsafe(block) => self.preview_block(&block.block),
            _ => Preview::default(),
        }
    }

    /// Adds the variables of the patterns in the condition of an `if`.
    fn preview_names(&mut self, condition: &Expr) {
        match condition {
            Expr::Binary(operation) => {
                self.preview_names(&operation.left);
                self.preview_names(&operation.right);
            }
            Expr::Group(group) => self.preview_names(&group.expr),
            Expr::Let(condition) => {
                let value = self.bindings.find(&condition.expr);
                self.bindings.introduce(&mut condition.pat.clone(), value);
            }
            Expr::Paren(parentheses) => self.preview_names(&parentheses.expr),
            _ => {}
        }
    }

    /// Looks at the last expression of a block, which can be a variable of the block.
    fn preview_block(&mut self, block: &Block) -> Preview {
        let Some((Stmt::Expr(last, None), statements)) = block.stmts.split_last() else {
            return Preview::default();
        };
        self.with_names(|tracer| {
            tracer.bindings.enter(block);
            for statement in statements {
                let Stmt::Local(local) = statement else {
                    continue;
                };
                let name = bindings::variable_of(&local.pat);
                let Some((name, init)) = name.zip(local.init.as_ref()) else {
                    tracer.bindings.introduce(&mut local.pat.clone(), None);
                    continue;
                };
                let value = tracer.preview(&init.expr);
                let is_stored = value.has_outcomes && !value.is_exclusive;
                let stored = is_stored.then_some(Stored {
                    result: usize::MAX,
                    is_reference: value.is_reference,
                    companion: None,
                    guard: None,
                    origin: None,
                });
                tracer.bindings.store(name, stored);
            }
            tracer.preview(last)
        })
    }

    /// Describes an expression whose value is a `Result`, and what happens with it.
    ///
    /// The caller describes what follows if the function continues.
    pub fn result(&mut self, expression: &mut Expr, sink: Sink) {
        if !attributes(expression).is_empty() {
            self.expression(expression);
            self.deliver(None, sink, Place::of(expression));
            return;
        }
        if let Some(stored) = self.bindings.find(expression) {
            self.variable(expression, stored, sink);
            return;
        }
        match expression {
            Expr::Await(operation) => {
                self.expressions += 1;
                let (slot, place) = self.operation(operation);
                if let Sink::Store(result) = sink {
                    self.push(Kind::Store {
                        result,
                        slot,
                        place,
                    });
                } else {
                    self.deliver_either(Condition::Succeeds { slot, place }, sink, place);
                }
            }
            Expr::Block(block) if block.label.is_none() => {
                self.expressions += 1;
                self.tail(&mut block.block, sink);
            }
            Expr::Call(call) if self.is_constructor(call, sink) => {
                self.expressions += 1;
                self.is_decisive = true;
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
                let (condition, then) = self.with_names(|tracer| {
                    let mut named = Vec::new();
                    let condition = tracer.condition(&mut branch.cond, &mut named);
                    let block = &mut branch.then_branch;
                    let then = tracer.part(|tracer| tracer.tail_with(named, block, sink));
                    (condition, then)
                });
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
            Expr::MethodCall(call) if self.keeps_outcome(call) => {
                self.expressions += 1;
                if let Some(stored) = self.bindings.find(&call.receiver)
                    && !self.is_tentative(sink)
                {
                    let reliance = if call.method == "as_ref" {
                        Evidence::Borrowed(&call.method)
                    } else {
                        Evidence::Value
                    };
                    self.rely(&call.receiver, stored, reliance);
                }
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

    /// Describes a variable that holds a result, and what happens with it.
    fn variable(&mut self, expression: &mut Expr, stored: Stored, sink: Sink) {
        let place = Place::of(expression);
        let reliance = match sink {
            Sink::Branch { .. } if self.provable(expression).is_none() => {
                self.expression(expression);
                self.deliver(None, sink, place);
                return;
            }
            Sink::Branch { .. } => Evidence::Pattern,
            Sink::Return | Sink::Propagate(_) | Sink::Store(_) => Evidence::Name,
        };
        if !self.is_tentative(sink) {
            self.rely(expression, stored, reliance);
        }
        self.expression(expression);
        self.inspect(stored.result, sink, place);
    }

    /// Whether this description only finds out if anything depends on an outcome that decides.
    fn is_tentative(&self, sink: Sink) -> bool {
        !self.is_refined() && matches!(sink, Sink::Branch { .. })
    }

    /// Describes what follows from the outcome of a stored result.
    fn inspect(&mut self, result: usize, sink: Sink, place: Place) {
        let is_tentative = self.is_tentative(sink);
        let Some(position) = self.bindings.inspect(result, is_tentative) else {
            self.deliver(None, sink, place);
            return;
        };
        if let Sink::Store(to) = sink {
            self.push(Kind::Copy {
                from: result,
                to,
                position,
            });
        } else {
            self.deliver_either(Condition::Stored { result, position }, sink, place);
        }
    }

    /// Describes what follows if a condition tells whether a result is a success.
    fn deliver_either(&mut self, condition: Condition, sink: Sink, place: Place) {
        let success = self.part(|tracer| tracer.deliver(Some(true), sink, place));
        let failure = self.part(|tracer| tracer.deliver(Some(false), sink, place));
        self.push(Kind::If(condition, success, failure));
    }

    /// Describes a call of `is_ok` or `is_err`, or `matches!` from the standard library, if it
    /// inspects a stored result.
    ///
    /// Returns nothing without describing anything if it does not.
    pub fn inspection(&mut self, expression: &mut Expr) -> Option<Condition> {
        if !attributes(expression).is_empty() {
            return None;
        }
        let call = match expression {
            Expr::Macro(invocation) => {
                let path = invocation.mac.path.clone();
                let Matches { mut value, pattern } = Matches::of(&invocation.mac)?;
                self.provable(&value)?;
                let count = self.expressions;
                let condition = self.match_outcome(&pattern, &mut value)?;
                self.expressions = count;
                if self.is_refined() {
                    self.require(&bindings::is_standard(&path));
                }
                self.expression(expression);
                return Some(condition);
            }
            Expr::MethodCall(call) => call,
            _ => return None,
        };
        let is_success = match &*call.method.unraw().to_string() {
            "is_ok" => true,
            "is_err" => false,
            _ => return None,
        };
        let stored = self.provable(&call.receiver)?;
        if !call.args.is_empty() {
            return None;
        }
        if self.is_refined() {
            self.rely(&call.receiver, stored, Evidence::Borrowed(&call.method));
        }
        self.expression(expression);
        let position = self.bindings.inspect(stored.result, !self.is_refined())?;
        let condition = Condition::Stored {
            result: stored.result,
            position,
        };
        Some(if is_success {
            condition
        } else {
            Condition::Not(Box::new(condition))
        })
    }

    /// Describes a block whose value is a `Result`, and what happens with it.
    pub fn tail(&mut self, block: &mut Block, sink: Sink) {
        self.tail_with(Vec::new(), block, sink);
    }

    /// Describes such a block that only runs if a pattern has given names to these slices.
    fn tail_with(&mut self, named: Vec<Named>, block: &mut Block, sink: Sink) {
        let end = Place::at(block.brace_token.span.close());
        self.within_block(block, |tracer, statements| {
            tracer.measure_block(named);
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
            (Sink::Store(result), _) => self.push(Kind::Learn(result, is_success)),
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
    ///
    /// If it is the value of a block, the results that the block has stored are forgotten together with
    /// those of the block around it. Otherwise, something would follow the decision, which then only
    /// jumps could express.
    fn outcome(&mut self, expression: &mut Expr) -> Condition {
        let (success, failure) = (self.scope_count, self.scope_count + 1);
        self.scope_count += 2;
        let sink = Sink::Branch { success, failure };
        let mut steps = self.part(|tracer| tracer.result(expression, sink));
        let is_forgotten =
            |step: &Step| step.conditions.is_empty() && matches!(step.kind, Kind::Forget(_));
        let length = steps
            .iter()
            .rev()
            .take_while(|step| is_forgotten(step))
            .count();
        let forgotten = steps.split_off(steps.len() - length);
        let Some((length, condition)) = decision(&steps, success, failure) else {
            steps.extend(forgotten);
            return Condition::Outcome {
                success,
                failure,
                steps,
            };
        };
        steps.truncate(length);
        debug_assert!(
            !steps.iter().any(|step| can_jump(step, [success, failure])),
            "nothing else must lead to the scopes that the condition replaces",
        );
        for step in forgotten {
            if let Kind::Forget(results) = step.kind {
                self.stored.extend(results);
            }
        }
        Condition::After(steps, Box::new(condition))
    }

    /// Describes whether a pattern matches, if that depends on the outcome of an operation.
    ///
    /// Returns nothing without describing anything if it does not.
    pub fn match_outcome(&mut self, pattern: &Pat, value: &mut Expr) -> Option<Condition> {
        if has_guard(pattern) {
            return None;
        }
        let optional = self.optional(value);
        if optional.is_none() && !self.has_outcomes(value) {
            return None;
        }
        let mut reliance = Reliance {
            is_optional: optional.is_some(),
            ..Reliance::default()
        };
        let reach = reach(pattern, &mut reliance);
        if reach.has_both() {
            return None;
        }
        self.prove(&reliance);
        self.prove_variables(&reliance);
        let condition = match optional {
            Some((slice, required)) => self.presence(value, &slice, required),
            None => self.outcome(value),
        };
        Some(Condition::Matches(Box::new(condition), reach))
    }

    /// Describes an `if let` without an `else`, for a contract that only has upper bounds.
    ///
    /// A name in `Ok(limit)` can be a constant, which only matches some values. If the body does nothing
    /// but perform operations, the other values have the same outcome and fewer effects, so the matching
    /// side covers them as well. Only otherwise does the name have to be a variable.
    ///
    /// Returns nothing without describing anything if the pattern does not depend on such a name.
    pub fn optional_if_let(&mut self, branch: &mut ExprIf) -> Option<(Condition, Steps)> {
        let Expr::Let(test) = &mut *branch.cond else {
            return None;
        };
        if !test.attrs.is_empty() || has_guard(&test.pat) || !self.has_outcomes(&test.expr) {
            return None;
        }
        let mut reliance = Reliance::default();
        let matched = reach(&test.pat, &mut reliance);
        if matched.has_both() || reliance.variables.is_empty() {
            return None;
        }
        self.prove(&reliance);
        let source = self.source(&test.expr);
        let condition = self.outcome(&mut test.expr);
        self.expressions += 1;
        let mut pattern = test.pat.clone();
        self.introduce(&mut pattern, source.as_ref());
        let then = self.part(|tracer| tracer.block(&mut branch.then_branch));
        let is_operation = |step: &Step| matches!(step.kind, Kind::Perform { .. });
        if !then.iter().all(is_operation) {
            self.prove_variables(&reliance);
        }
        Some((Condition::Matches(Box::new(condition), matched), then))
    }

    /// Describes the outcome that decides between patterns, and which outcomes lead to each of them.
    ///
    /// Returns nothing without describing anything if they do not depend on the outcome.
    pub fn select_outcome<'a>(
        &mut self,
        patterns: impl Iterator<Item = (&'a Pat, bool)>,
        value: &mut Expr,
    ) -> Option<(Condition, Vec<Reach>)> {
        let optional = self.optional(value);
        if optional.is_none() && !self.has_outcomes(value) {
            return None;
        }
        let mut reliance = Reliance {
            is_optional: optional.is_some(),
            ..Reliance::default()
        };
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
        let condition = match optional {
            Some((slice, required)) => self.presence(value, &slice, required),
            None => self.outcome(value),
        };
        Some((condition, reaches))
    }

    /// Requires that the paths in a pattern are variants, unless the description is not valid anyway.
    ///
    /// Only `Some` has fields, whatever the name is, so the types prove that already.
    fn prove(&mut self, reliance: &Reliance) {
        for (path, is_success) in &reliance.paths {
            if !reliance.is_optional {
                self.prove_variant(path, *is_success);
            } else if !is_success {
                self.prove_nothing(path);
            }
        }
    }

    /// Requires that a path is `None`. A variable with this name would match everything.
    fn prove_nothing(&mut self, path: &Path) {
        let span = Place::of(path).last;
        let name = path.to_token_stream().to_string().replace(' ', "");
        let message = format!("`{name}` is not the variant of `core::option::Option` here");
        let is_variant = names::variable("is_variant", Span::call_site());
        let assertion = quote_spanned!(span=> ::core::assert!(#is_variant, #message));
        let check = quote! {
            let #is_variant = !::core::matches!(::core::option::Option::Some(()), #path);
            #assertion;
        };
        self.proofs.add(name, &self.conditions, &check);
    }

    /// Requires that names in a pattern are variables, and not constants.
    fn prove_variables(&mut self, reliance: &Reliance) {
        if self.is_refined() || reliance.is_optional {
            self.prove_names(&reliance.variables);
        }
    }

    /// Requires that a literal is a possible length, if that is not certain on every target.
    ///
    /// A crate can allow `overflowing_literals`. Then `5_000_000_000` would be another number with 32 bits.
    pub fn prove_literal(&mut self, number: u64) {
        if number > u16::MAX.into() {
            let message = format!("{number} is greater than any length on this target");
            let number = Literal::u128_suffixed(number.into());
            let check = quote! {
                ::core::assert!(
                    ::core::primitive::usize::MAX as ::core::primitive::u128 >= #number,
                    #message,
                );
            };
            self.proofs
                .add(number.to_string(), &self.conditions, &check);
        }
    }

    /// Requires that names are variables where a pattern introduces them.
    pub fn prove_names(&mut self, names: &[&Ident]) {
        self.proofs.prove(&self.conditions, names.iter().copied());
    }

    /// Requires that a path is a variant of `Result`.
    ///
    /// The path can lead through an alias that determines the type of the error, so that type is left
    /// open. No such value can be created, but the other variant is enough to tell both apart.
    fn prove_variant(&mut self, path: &Path, is_success: bool) {
        if !self.is_refined() {
            return;
        }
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

/// The condition for the jump to the first scope, if the steps end with nothing but a decision between
/// two scopes, and the number of steps before it.
fn decision(steps: &[Step], success: usize, failure: usize) -> Option<(usize, Condition)> {
    if let Some((Step { conditions, kind }, others)) = steps.split_last()
        && let Kind::If(condition, then, otherwise) = kind
    {
        let is_direct = conditions.is_empty()
            && ends_with_jumps(then, &[success]) == Some(0)
            && ends_with_jumps(otherwise, &[failure]) == Some(0);
        return is_direct.then(|| (others.len(), condition.clone()));
    }
    let endings = [
        (&[success, failure][..], Condition::unknown()),
        (&[success], Condition::Known(true)),
        (&[failure], Condition::Known(false)),
    ];
    endings
        .into_iter()
        .find_map(|(scopes, condition)| Some((ends_with_jumps(steps, scopes)?, condition)))
}

/// Whether something in a step jumps to one of these scopes.
fn can_jump(step: &Step, scopes: [usize; 2]) -> bool {
    let is_target = |scope: &usize| scopes.contains(scope);
    let mut parts = step.kind.parts().into_iter().flatten();
    matches!(&step.kind, Kind::Jump(jump) if jump.scopes.iter().any(is_target))
        || parts.any(|step| can_jump(step, scopes))
}

/// The number of steps before the last ones, if those only jump to each of these scopes.
fn ends_with_jumps(steps: &[Step], scopes: &[usize]) -> Option<usize> {
    let length = steps.len().checked_sub(scopes.len() + 1)?;
    let (diverge, jumps) = steps[length..].split_last()?;
    let is_jump = |(step, scope): (&Step, &usize)| {
        let is_right = matches!(&step.kind, Kind::Jump(jump) if jump.scopes == [*scope]);
        is_right && step.conditions.is_empty()
    };
    let is_end = matches!(diverge.kind, Kind::Diverge) && diverge.conditions.is_empty();
    (is_end && jumps.iter().zip(scopes).all(is_jump)).then_some(length)
}
