//! Tries every small program that stores two results of operations in variables.
//!
//! The first operation reads twice if it succeeds, and once or twice otherwise. The second one writes
//! instead. So a contract that is as narrow as possible tells the results and their outcomes apart, and
//! the compiler has to know both.

use efekt_testing::Program;
use efekt_testing::compiler::{Decision, Subject};
use efekt_testing::contract::{Bound, Contract, Notation};
use efekt_testing::interpreter::explore;
use efekt_testing::profile::Profile;
use efekt_testing::program::{
    self, Access, Arm, Binding, Condition, Conversion, Declaration, Expression, Fallible, Handling,
    LABELS, Operation, Pattern, Spelled,
};
use efekt_testing::subject::compiler;

/// The functions that each program can call.
const READS: usize = 0;
const WRITES: usize = 1;

/// The variables.
const FIRST: usize = 0;
const SECOND: usize = 1;
const INNER: usize = 2;

/// A value that nobody looks at.
const NUMBER: Expression = Expression::Number(1);

/// An effect that has nothing to do with the variables.
const SEND: Expression = Expression::Operate(Operation::Send, Handling::Ignore);

const fn binding(id: usize, name: u8) -> Binding {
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

const fn local(id: usize) -> Fallible {
    Fallible::Local(id, Access::Plain)
}

fn end(is_success: bool) -> Fallible {
    Fallible::Construct(Spelled::Short, is_success, Box::new(NUMBER))
}

fn choose(condition: Condition, then: Fallible, otherwise: Fallible) -> Fallible {
    Fallible::If(Box::new(condition), Box::new(then), Box::new(otherwise))
}

fn when(condition: Condition, then: Expression) -> Expression {
    Expression::Branch(Box::new(condition), Box::new(then), Box::new(NUMBER))
}

fn exit(result: Fallible) -> Expression {
    Expression::Exit(Box::new(result))
}

fn propagate(id: usize) -> Expression {
    Expression::Propagate(Box::new(local(id)))
}

fn decide(value: Fallible, [success, failure]: [Fallible; 2]) -> Fallible {
    let arms = [(true, success), (false, failure)].map(|(is_success, body)| Arm {
        condition: None,
        pattern: Pattern::Variant(Spelled::Short, is_success, program::Part::Any, false),
        guard: None,
        body,
    });
    Fallible::Match(Box::new(value), arms.into())
}

/// A part of a program, and whether the compiler follows every outcome in it.
///
/// It does not if the effects depend on more than one outcome, because it counts them for only one of
/// them. The iterations of a loop have the same effects for every outcome.
type Part<T> = (bool, T);

/// Where the second result can come from.
fn sources() -> Vec<Part<Fallible>> {
    let write = || Fallible::Call(WRITES);
    let first = || local(FIRST);
    vec![
        (true, write()),
        (true, first()),
        (true, Fallible::Convert(Conversion::Map, Box::new(first()))),
        (true, decide(first(), [end(false), end(true)])),
        (
            false,
            choose(Condition::Succeeds(first()), write(), end(true)),
        ),
        (
            false,
            choose(Condition::Succeeds(first()), end(true), write()),
        ),
        (false, choose(Condition::Fails(first()), first(), write())),
        (false, choose(Condition::Decide, first(), write())),
    ]
}

/// What can happen before the function ends.
fn statements() -> Vec<Part<Vec<Expression>>> {
    let is_ok = |id| Box::new(Condition::Succeeds(local(id)));
    let is_err = |id| Box::new(Condition::Fails(local(id)));
    let mut all = vec![
        (true, Vec::new()),
        (
            false,
            vec![when(Condition::And(is_ok(FIRST), is_err(SECOND)), SEND)],
        ),
        (
            false,
            vec![when(Condition::Or(is_err(FIRST), is_ok(SECOND)), SEND)],
        ),
    ];
    for id in [FIRST, SECOND] {
        let inner = Expression::Let(
            binding(INNER, 0),
            Box::new(Fallible::Call(WRITES)),
            vec![propagate(id), propagate(INNER)],
            Box::new(NUMBER),
        );
        let hidden = Expression::Block(None, vec![inner], Box::new(NUMBER));
        let repeated = Expression::For(None, 2, vec![when(*is_err(id), exit(end(true)))]);
        all.extend([
            (true, vec![propagate(id)]),
            (true, vec![when(*is_ok(id), SEND)]),
            (true, vec![when(*is_err(id), exit(local(id)))]),
            (true, vec![when(*is_ok(id), exit(end(false)))]),
            (false, vec![repeated]),
        ]);
        if id == SECOND {
            all.push((true, vec![hidden]));
        }
    }
    all
}

/// What the function can return.
fn ends() -> Vec<Fallible> {
    vec![
        local(FIRST),
        local(SECOND),
        decide(local(FIRST), [local(SECOND), end(false)]),
        choose(
            Condition::Succeeds(local(SECOND)),
            local(FIRST),
            local(SECOND),
        ),
        end(true),
    ]
}

/// Functions whose number of effects depends on the outcome.
fn helpers() -> [(Vec<Expression>, Fallible); 2] {
    [Operation::Read, Operation::Write].map(|operation| {
        let first = Expression::Operate(operation, Handling::Propagate);
        (vec![first], Fallible::Operate(operation))
    })
}

fn assemble(source: &Fallible, statements: &[Expression], end: &Fallible) -> Program {
    let second = Fallible::Let(
        binding(SECOND, 1),
        Box::new(source.clone()),
        statements.to_vec(),
        Box::new(end.clone()),
    );
    let first = Fallible::Let(
        binding(FIRST, 0),
        Box::new(Fallible::Call(READS)),
        Vec::new(),
        Box::new(second),
    );
    let functions = helpers().into_iter().chain([(Vec::new(), first)]);
    let (functions, results) = functions
        .map(|(statements, result)| (statements, Some(result)))
        .unzip();
    Program {
        functions,
        results,
        parameters: Vec::new(),
        is_reversed: false,
    }
}

/// Contracts in which one bound is too narrow by one, and all others are as narrow as possible.
fn too_narrow(contract: &Contract) -> Vec<Contract> {
    let mut contracts = Vec::new();
    for label in 0..LABELS {
        for is_success in [true, false] {
            let bounds = |contract: &Contract| {
                if is_success {
                    contract.success
                } else {
                    contract.failure
                }
            };
            let (least, greatest) = bounds(contract)[label].range();
            let narrower = [
                Some(Bound::Between(least + 1, greatest.max(least + 1))),
                greatest
                    .checked_sub(1)
                    .map(|greatest| Bound::Between(least.min(greatest), greatest)),
            ];
            contracts.extend(narrower.into_iter().flatten().map(|bound| {
                let mut contract = contract.clone();
                if is_success {
                    contract.success[label] = bound;
                } else {
                    contract.failure[label] = bound;
                }
                contract
            }));
        }
    }
    contracts
}

/// Checks that the compiler accepts no contract that is too narrow, and that it knows every bound of
/// each program whose outcomes it follows.
#[test]
fn stored_results_are_counted_exactly() {
    let one = statements();
    let two = one.iter().flat_map(|(is_first_followed, first)| {
        let both = |(is_followed, second): &Part<Vec<_>>| {
            let statements = [&**first, second].concat();
            (*is_first_followed && *is_followed, statements)
        };
        one.iter().map(both).collect::<Vec<_>>()
    });
    let statements = Profile::current().choose(one.clone(), two.clone().collect(), two.collect());
    let mut subjects = Vec::new();
    let mut programs = 0;
    for (is_source_followed, source) in sources() {
        for (is_followed, statements) in &statements {
            let is_followed = *is_followed && is_source_followed;
            for end in ends() {
                let program = assemble(&source, statements, &end);
                let executions = explore(&program, program.functions.len() - 1);
                assert!(executions.is_exhaustive);
                let contract = Contract::narrowest_by_outcome(&executions.all, Notation::Split);
                let subject = |contract| {
                    Subject::with_notation(program.clone(), contract, |_| Notation::Split)
                };
                programs += 1;
                subjects.push((Some(is_followed), subject(contract.clone())));
                let invalid = too_narrow(&contract).into_iter().map(subject);
                let invalid = invalid.filter(|subject| subject.violation().is_some());
                subjects.extend(invalid.map(|subject| (None, subject)));
            }
        }
    }
    let (is_valid, subjects): (Vec<_>, Vec<_>) = subjects.into_iter().unzip();
    let decisions = compiler(env!("CARGO_TARGET_TMPDIR")).check(&subjects);
    let decisions = decisions.unwrap_or_else(|failure| panic!("{failure}"));
    let results = is_valid.iter().zip(subjects.iter().zip(&decisions));
    let mistakes = results.filter(|(is_valid, (_, decision))| match decision {
        Decision::Accepted => is_valid.is_none(),
        Decision::Rejected(_) => **is_valid == Some(true),
        Decision::Undecided(_) | Decision::Invalid(_) => true,
    });
    let mistakes: Vec<_> = mistakes
        .map(|(_, (subject, decision))| format!("{}// {decision:?}\n", subject.source()))
        .collect();
    let results = is_valid.iter().zip(&decisions);
    let rejected = results.filter(|(is_valid, decision)| {
        is_valid.is_some() && matches!(decision, Decision::Rejected(_))
    });
    println!(
        "{programs} programs, {} contracts, {} exact ones rejected",
        subjects.len(),
        rejected.count()
    );
    let count = mistakes.len();
    assert!(mistakes.is_empty(), "{count} mistakes\n{}", mistakes[0]);
}
