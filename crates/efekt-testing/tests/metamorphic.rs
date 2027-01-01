//! Changes programs in ways that must not change the decision of the compiler.

use efekt_testing::Program;
use efekt_testing::compiler::{Compiler, Decision, Subject};
use efekt_testing::contract::{Bound, Contract, Notation};
use efekt_testing::interpreter::explore;
use efekt_testing::precision::is_about_names;
use efekt_testing::profile::settings;
use efekt_testing::program::{
    Access, Arm, Binding, Condition, Declaration, Dialect, Expression, Fallible, Handling, Label,
    OPERATIONS, Part, Pattern, Spelled, TOPICS, Wrapper,
};
use efekt_testing::search;
use efekt_testing::subject::compiler;
use efekt_testing::unroll::unroll;
use hegel::{TestCase, generators as gs};

/// A change of a program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Change {
    /// Puts every expression into another one that has the same value and effects.
    Wrap(Wrapper),
    /// Puts every expression into a block.
    Block,
    /// Exchanges the names of the labels.
    Rename,
    /// Writes no label as a raw identifier, although a scope and its `break` can differ in that.
    Unraw,
    /// Lists services and effects in the other order.
    Reverse,
    /// Exchanges the branches of every `if`.
    Exchange,
    /// Writes the iterations of every `for` one after the other. The compiler knows more about them
    /// if it cannot count the iterations of the loop.
    Unroll,
    /// Adds statements that do not exist in the compiled program.
    Disabled(usize),
    /// Allows the last function one effect more and one less. For the others, this would also add
    /// effects to the functions that call them.
    Weaken,
    /// Writes the bounds of every contract for each outcome, even if both are the same. The compiler
    /// then relies on the names of variants, so it knows more about the function.
    Split,
    /// Puts every result that a function returns into a block.
    Enclose,
    /// Takes every result that a function returns apart, and puts it together again.
    Rebuild,
    /// Gives every variable for a result a name of its own.
    Name,
    /// Moves every result to another variable before it reaches its own one.
    Alias,
    /// Puts every result of an operation or a constructor into a variable, and uses that instead.
    Keep,
    /// Puts every variable for a result into a block of its own, or into the one around it. There, it
    /// must not hide another one, so that all of them have to have a name of their own.
    Scope,
    /// Looks at the outcome of every result in a variable, without doing anything about it. The compiler
    /// then relies on the names of the variants that the value consists of.
    Look,
}

const CHANGES: [Change; 18] = [
    Change::Wrap(Wrapper::Parentheses),
    Change::Wrap(Wrapper::Negation),
    Change::Wrap(Wrapper::Cast),
    Change::Wrap(Wrapper::Reference),
    Change::Wrap(Wrapper::Field),
    Change::Wrap(Wrapper::Element),
    Change::Wrap(Wrapper::Repetition),
    Change::Wrap(Wrapper::Binding),
    Change::Block,
    Change::Rename,
    Change::Unraw,
    Change::Reverse,
    Change::Exchange,
    Change::Disabled(1),
    Change::Disabled(3),
    Change::Weaken,
    Change::Unroll,
    Change::Unroll,
];

/// The changes of programs whose contracts depend on the outcome.
const OUTCOME_CHANGES: [Change; 14] = [
    Change::Wrap(Wrapper::Parentheses),
    Change::Wrap(Wrapper::Binding),
    Change::Block,
    Change::Rename,
    Change::Reverse,
    Change::Exchange,
    Change::Disabled(1),
    Change::Weaken,
    Change::Split,
    Change::Split,
    Change::Enclose,
    Change::Enclose,
    Change::Rebuild,
    Change::Rebuild,
];

/// The changes of variables for results.
///
/// All of them keep the executions, and so the outcomes. The compiler must also decide the same.
const VARIABLE_CHANGES: [Change; 13] = [
    Change::Name,
    Change::Name,
    Change::Alias,
    Change::Alias,
    Change::Keep,
    Change::Keep,
    Change::Scope,
    Change::Look,
    Change::Look,
    Change::Reverse,
    Change::Block,
    Change::Enclose,
    Change::Weaken,
];

/// Applies a function to every variable for a result.
fn bindings(program: &mut Program, mut visitor: impl FnMut(&mut Binding)) {
    program.visit(&mut |expression| {
        if let Expression::Let(binding, ..) = expression {
            visitor(binding);
        }
    });
    program.visit_results(&mut |result| {
        if let Fallible::Let(binding, ..) = result {
            visitor(binding);
        }
    });
}

/// Creates variables that differ from all others, in their name too.
struct Fresh {
    id: usize,
    name: u8,
}

impl Fresh {
    fn new(program: &mut Program) -> Self {
        let mut fresh = Self { id: 0, name: 0 };
        bindings(program, |Binding { id, name, .. }| {
            fresh.id = fresh.id.max(*id + 1);
            fresh.name = fresh.name.max(*name + 1);
        });
        fresh
    }

    fn variable(&mut self) -> Binding {
        let Self { id, name } = *self;
        (self.id, self.name) = (id + 1, name + 1);
        Binding {
            id,
            name,
            is_argument: false,
            is_raw: false,
            declaration: Declaration::Plain,
            is_flat: true,
            flipped: None,
        }
    }
}

/// Whether a variable is introduced by a `let`, for which the compiler sees where the value is from.
fn is_let(binding: &Binding) -> bool {
    !matches!(
        binding.declaration,
        Declaration::Arm | Declaration::Condition
    )
}

/// Looks at the outcome of a variable that has just been introduced.
fn look(binding: &Binding, statements: &mut Vec<Expression>) {
    let is_result = binding.declaration != Declaration::Borrowed;
    if is_let(binding) && is_result {
        let result = Fallible::Local(binding.id, Access::Plain);
        let condition = Condition::Succeeds(result);
        let numbers = [1, 2].map(|number| Box::new(Expression::Number(number)));
        let [then, otherwise] = numbers;
        statements.insert(0, Expression::Branch(Box::new(condition), then, otherwise));
    }
}

fn relabel(expression: &mut Expression, change: impl Fn(&mut Label)) {
    match expression {
        Expression::Block(Some(label), ..)
        | Expression::Loop(Some(label), _)
        | Expression::While(Some(label), ..)
        | Expression::For(Some(label), ..)
        | Expression::Range(Some(label), ..)
        | Expression::Repeat(Some(label), ..)
        | Expression::Until(Some(label), ..)
        | Expression::Break(Some(label), _)
        | Expression::Continue(Some(label)) => change(label),
        _ => {}
    }
}

/// Whether an expression can be where a `Result` is expected, although other expressions are numbers.
fn never_has_value(expression: &Expression) -> bool {
    match expression {
        Expression::Break(..)
        | Expression::Continue(_)
        | Expression::Exit(_)
        | Expression::Panic => true,
        Expression::Block(None, _, value) | Expression::Wrap(_, value) => never_has_value(value),
        _ => false,
    }
}

impl Change {
    fn apply_to_variables(self, program: &mut Program) {
        match self {
            Self::Name => {
                let mut fresh = Fresh::new(program);
                bindings(program, |binding| {
                    *binding = Binding {
                        name: fresh.variable().name,
                        is_argument: false,
                        ..*binding
                    };
                });
            }
            Self::Scope => {
                Self::Name.apply_to_variables(program);
                bindings(program, |binding| binding.is_flat ^= true);
            }
            Self::Alias => alias(program),
            Self::Keep => {
                let mut fresh = Fresh::new(program);
                program.visit_results(&mut |result| {
                    let is_source = matches!(
                        result,
                        Fallible::Operate(_)
                            | Fallible::Call(_)
                            | Fallible::Combine(..)
                            | Fallible::Pass(_)
                            | Fallible::Construct(..)
                    );
                    if is_source {
                        let binding = fresh.variable();
                        let value = Fallible::Local(binding.id, Access::Plain);
                        let source = Box::new(result.clone());
                        *result = Fallible::Let(binding, source, Vec::new(), Box::new(value));
                    }
                });
            }
            Self::Look => {
                program.visit(&mut |expression| {
                    if let Expression::Let(binding, _, statements, _) = expression {
                        look(binding, statements);
                    }
                });
                program.visit_results(&mut |result| {
                    if let Fallible::Let(binding, _, statements, _) = result {
                        look(binding, statements);
                    }
                });
            }
            _ => unreachable!("this change is not about variables"),
        }
    }

    fn apply(self, subject: &Subject) -> Subject {
        let mut subject = subject.clone();
        let Subject { program, contracts } = &mut subject;
        let take = |expression: &mut Expression| {
            Box::new(std::mem::replace(expression, Expression::Number(0)))
        };
        match self {
            Self::Wrap(wrapper) => {
                let has_results = !program.all_results().is_empty();
                program.visit(&mut |expression| {
                    let can_replace_result = has_results && never_has_value(expression);
                    if !can_replace_result {
                        *expression = Expression::Wrap(wrapper, take(expression));
                    }
                });
            }
            Self::Block => program.visit(&mut |expression| {
                *expression = Expression::Block(None, Vec::new(), take(expression));
            }),
            Self::Rename => program.visit(&mut |expression| {
                relabel(expression, |label| label.name ^= 1);
            }),
            Self::Unraw => program.visit(&mut |expression| {
                relabel(expression, |label| label.is_raw = false);
            }),
            Self::Reverse => program.is_reversed = !program.is_reversed,
            Self::Unroll => unroll(program),
            Self::Exchange => program.visit(&mut |expression| {
                if let Expression::If(then, otherwise) = expression {
                    std::mem::swap(then, otherwise);
                }
            }),
            Self::Disabled(condition) => {
                for function in &mut program.functions {
                    for (index, operation) in OPERATIONS.into_iter().enumerate() {
                        let operation = Expression::Operate(operation, Handling::Propagate);
                        let disabled = Expression::Conditional(condition, Box::new(operation));
                        function.insert(index.min(function.len()), disabled);
                    }
                }
            }
            Self::Split => {
                for contract in contracts {
                    contract.notation = Notation::Split;
                }
            }
            Self::Enclose => {
                for result in program.results.iter_mut().flatten() {
                    *result = Fallible::Block(Vec::new(), Box::new(result.clone()));
                }
            }
            Self::Rebuild => {
                for result in program.results.iter_mut().flatten() {
                    let arms = [true, false].map(|is_success| Arm {
                        condition: None,
                        pattern: Pattern::Variant(Spelled::Short, is_success, Part::Bound, false),
                        guard: None,
                        body: Fallible::Construct(
                            Spelled::Short,
                            is_success,
                            Box::new(Expression::Bound),
                        ),
                    });
                    *result = Fallible::Match(Box::new(result.clone()), arms.into());
                }
            }
            Self::Name | Self::Scope | Self::Alias | Self::Keep | Self::Look => {
                self.apply_to_variables(program);
            }
            Self::Weaken => {
                let bounds =
                    contracts.iter_mut().rev().take(1).flat_map(|contract| {
                        contract.success.iter_mut().chain(&mut contract.failure)
                    });
                for bound in bounds {
                    let (least, greatest) = bound.range();
                    let least = least.saturating_sub(1);
                    *bound = match greatest.checked_add(1) {
                        Some(greatest) => Bound::Between(least, greatest),
                        None => Bound::AtLeast(least),
                    };
                }
            }
        }
        subject
    }
}

/// Moves the value of every variable through another one.
fn alias(program: &mut Program) {
    let mut fresh = Fresh::new(program);
    program.visit(&mut |expression| {
        if let Expression::Let(binding, value, ..) = expression
            && is_let(binding)
        {
            let first = fresh.variable();
            let alias = Fallible::Local(first.id, Access::Plain);
            let value = std::mem::replace(&mut **value, alias);
            let inner = Box::new(expression.clone());
            *expression = Expression::Let(first, Box::new(value), Vec::new(), inner);
        }
    });
    program.visit_results(&mut |result| {
        if let Fallible::Let(binding, value, ..) = result
            && is_let(binding)
        {
            let first = fresh.variable();
            let alias = Fallible::Local(first.id, Access::Plain);
            let value = std::mem::replace(&mut **value, alias);
            let inner = Box::new(result.clone());
            *result = Fallible::Let(first, Box::new(value), Vec::new(), inner);
        }
    });
}

/// Whether the compiler might not follow a variable only because of its name.
///
/// If it does after a change, it can accept more. But it also relies on more, for example that the names
/// in a pattern are no constants.
///
/// That happens if a macro has an argument with the name of one of its own variables, which `#[effect]`
/// cannot tell apart. It also happens if a pattern introduces a variable, and another one has the same
/// name, because a pattern has no place for a companion.
fn depends_on_names(subject: &Subject) -> bool {
    let Program {
        functions, results, ..
    } = &subject.program;
    (0..functions.len()).any(|index| {
        let mut function = Program {
            functions: vec![functions[index].clone()],
            results: vec![results.get(index).cloned().flatten()],
            ..subject.program.clone()
        };
        let mut variables = Vec::new();
        bindings(&mut function, |binding| variables.push(*binding));
        let is_confused = |first: &Binding, second: &Binding| {
            let is_other =
                first.is_argument != second.is_argument || !is_let(first) && first.id != second.id;
            first.name == second.name && is_other
        };
        variables.iter().any(|first| {
            let mut others = variables.iter();
            others.any(|second| is_confused(first, second))
        })
    })
}

/// Whether the decision about the changed program is right.
fn is_preserved(
    subject: &Subject,
    changes: &[Change],
    before: &Decision,
    after: &Decision,
) -> bool {
    let is_accepted = *after == Decision::Accepted;
    let relies_on_names = |change: &_| match change {
        Change::Split | Change::Look => true,
        Change::Name | Change::Scope => depends_on_names(subject),
        _ => false,
    };
    match (before, after) {
        (Decision::Accepted, Decision::Rejected(message) | Decision::Undecided(message))
            if changes.iter().any(relies_on_names) && is_about_names(message) =>
        {
            return true;
        }
        (Decision::Accepted, _) => return is_accepted,
        _ => {}
    }
    let is_easier = |change: &_| match change {
        Change::Weaken | Change::Unroll | Change::Split | Change::Rebuild => true,
        Change::Name | Change::Scope => depends_on_names(subject),
        _ => false,
    };
    changes.iter().any(is_easier) || !is_accepted
}

/// Whether a program does the same if its loops are written out.
fn is_unrolled(program: &Program) -> bool {
    let mut other = program.clone();
    unroll(&mut other);
    let main = program.functions.len() - 1;
    explore(program, main).all == explore(&other, main).all
}

/// Whether a change of variables keeps the executions.
fn has_same_executions(before: &Subject, after: &Subject, changes: &[Change]) -> bool {
    let is_about_variables = |change| VARIABLE_CHANGES.contains(change);
    let executions = |subject: &Subject| {
        let main = subject.program.functions.len() - 1;
        explore(&subject.program, main).all
    };
    !changes.iter().all(is_about_variables) || executions(before) == executions(after)
}

/// Generates a program and up to four changes.
///
/// Most contracts are as narrow as possible, but not too narrow. If the compiler rejected the program
/// anyway, a change could not make a difference.
fn draw(tc: &TestCase) -> (Subject, Vec<Change>) {
    let number =
        |greatest: usize| tc.draw_silent(gs::integers::<usize>().min_value(0).max_value(greatest));
    let mut subject = Subject::draw(tc, Dialect::Extended);
    if number(3) > 0 {
        let executions = explore(&subject.program, subject.program.functions.len() - 1);
        subject = Subject::new(subject.program, Contract::narrowest(&executions.all));
    }
    let length = 1 + number(3);
    let changes = (0..length).map(|_| CHANGES[number(CHANGES.len() - 1)]);
    (subject, changes.collect())
}

/// Like [`draw`], for contracts that depend on the outcome.
fn draw_outcomes(tc: &TestCase) -> (Subject, Vec<Change>) {
    let number =
        |greatest: usize| tc.draw_silent(gs::integers::<usize>().min_value(0).max_value(greatest));
    let mut subject = Subject::draw(tc, Dialect::Outcomes);
    if number(3) > 0 {
        let notations = [Notation::Split, Notation::Mixed, Notation::Flat];
        let notations = [(); 3].map(|()| notations[number(2)]);
        let executions = explore(&subject.program, subject.program.functions.len() - 1);
        let contract = match notations[0] {
            Notation::Flat => Contract::narrowest(&executions.all),
            notation => Contract::narrowest_by_outcome(&executions.all, notation),
        };
        subject = Subject::with_notation(subject.program, contract, |function| {
            notations[(function + 1) % 3]
        });
    }
    let length = 1 + number(3);
    let changes = (0..length).map(|_| OUTCOME_CHANGES[number(OUTCOME_CHANGES.len() - 1)]);
    (subject, changes.collect())
}

/// Like [`draw_outcomes`], for programs with variables for results.
fn draw_variables(tc: &TestCase) -> (Subject, Vec<Change>) {
    let number =
        |greatest: usize| tc.draw_silent(gs::integers::<usize>().min_value(0).max_value(greatest));
    let topic = TOPICS[number(TOPICS.len() - 1)];
    let mut subject = Subject::draw(tc, Dialect::Locals(topic));
    if number(3) > 0 {
        let executions = explore(&subject.program, subject.program.functions.len() - 1);
        let contract = Contract::narrowest_by_outcome(&executions.all, Notation::Split);
        subject = Subject::with_notation(subject.program, contract, |_| Notation::Split);
    }
    let length = 1 + number(2);
    let changes = (0..length).map(|_| VARIABLE_CHANGES[number(VARIABLE_CHANGES.len() - 1)]);
    (subject, changes.collect())
}

fn examine(compiler: &Compiler, cases: &[(Subject, Vec<Change>)]) -> Vec<Option<String>> {
    let changed = cases.iter().map(|(subject, changes)| {
        let subject = subject.clone();
        changes
            .iter()
            .fold(subject, |subject, change| change.apply(&subject))
    });
    let subjects = cases.iter().map(|(subject, _)| subject.clone());
    let subjects: Vec<_> = subjects.chain(changed).collect();
    let decisions = compiler.check(&subjects);
    let decisions = decisions.unwrap_or_else(|failure| panic!("{failure}"));
    let accepted = decisions
        .iter()
        .filter(|decision| **decision == Decision::Accepted);
    if cases.len() > 1 {
        println!(
            "{} pairs, {} accepted programs",
            cases.len(),
            accepted.count()
        );
    }
    let results = cases.iter().enumerate().map(|(index, (subject, changes))| {
        let other = index + cases.len();
        let (before, after) = (&decisions[index], &decisions[other]);
        let failure = || {
            let (source, changed) = (subject.source(), subjects[other].source());
            format!("{source}// {before:?}\n\n// {changes:?}\n{changed}// {after:?}")
        };
        let is_right = is_preserved(subject, changes, before, after)
            && is_unrolled(&subject.program)
            && has_same_executions(subject, &subjects[other], changes);
        (!is_right).then(failure)
    });
    results.collect()
}

#[test]
fn equivalent_programs_have_the_same_decision() {
    compare(draw);
}

#[test]
fn equivalent_results_have_the_same_decision() {
    compare(draw_outcomes);
}

#[test]
fn equivalent_variables_have_the_same_decision() {
    compare(draw_variables);
}

fn compare(draw: fn(&TestCase) -> (Subject, Vec<Change>)) {
    let compiler = compiler(env!("CARGO_TARGET_TMPDIR"));
    let settings = || settings(600, 6_000, 60_000);
    let cases = search::collect(settings(), draw);
    let failures = examine(&compiler, &cases);
    let known: Vec<_> = cases.into_iter().zip(failures).collect();
    let examine = |case: &_| examine(&compiler, std::slice::from_ref(case)).remove(0);
    search::report(settings(), draw, &known, examine);
}
