//! Tries every small program that stores two results of operations in variables.
//!
//! The first operation reads twice if it succeeds, and once or twice otherwise. The second one writes
//! instead. So a contract that is as narrow as possible tells the results and their outcomes apart, and
//! the compiler has to know both.

use std::slice;

use efekt_testing::Program;
use efekt_testing::compiler::{Decision, Subject};
use efekt_testing::contract::{Bound, Contract, Notation};
use efekt_testing::interpreter::explore;
use efekt_testing::profile::Profile;
use efekt_testing::program::{
    self, Access, Arm, Binding, Condition, Conversion, Declaration, Expression, Fallible, Handling,
    LABELS, Label, Operation, Pattern, Setting, Spelled,
};
use efekt_testing::subject::{UNLIMITED, compiler};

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

/// The opposite of a result. The compiler does not know what the function does.
fn flip(value: Fallible) -> Fallible {
    Fallible::Convert(Conversion::Flip, Box::new(value))
}

/// `if matches!(.., Ok(_) if ..) {} else { .. }`
fn unless_guarded(id: usize, then: Expression) -> Expression {
    let pattern = Pattern::Variant(Spelled::Short, true, program::Part::Any, false);
    let condition = Condition::Guarded(pattern, local(id), Box::new(Condition::Decide));
    when(Condition::Not(Box::new(condition)), then)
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

/// Sources that have several values, or that change the variable for the first result.
fn mixed_sources() -> Vec<Fallible> {
    let own = Fallible::Let(
        binding(INNER, 2),
        Box::new(Fallible::Call(WRITES)),
        vec![SEND],
        Box::new(local(INNER)),
    );
    let changed = Fallible::Let(
        Binding {
            declaration: Declaration::MutableArm,
            ..binding(INNER, 2)
        },
        Box::new(local(FIRST)),
        vec![Expression::Set(
            INNER,
            Setting::Assignment,
            Box::new(flip(local(INNER))),
        )],
        Box::new(local(INNER)),
    );
    let opposite = decide(local(FIRST), [end(false), end(true)]);
    vec![
        choose(Condition::Decide, opposite.clone(), end(false)),
        choose(Condition::Decide, end(true), opposite),
        choose(Condition::Decide, own, end(false)),
        choose(Condition::Decide, end(true), flip(end(true))),
        changed,
    ]
}

/// Puts a statement into another one.
type Place = fn(Expression) -> Expression;

/// Places that the function passes on some ways only, or whose knowledge does not hold after them.
fn places() -> Vec<Part<Place>> {
    const LABEL: Label = Label {
        name: 0,
        is_raw: false,
    };

    fn block(label: Option<Label>, statements: Vec<Expression>) -> Expression {
        Expression::Block(label, statements, Box::new(NUMBER))
    }

    fn leave() -> Expression {
        Expression::Break(Some(LABEL), Some(Box::new(NUMBER)))
    }

    vec![
        (false, |statement| {
            let before = when(Condition::Decide, leave());
            block(Some(LABEL), vec![before, statement])
        }),
        (false, |statement| {
            let then = block(None, vec![statement, leave()]);
            block(Some(LABEL), vec![when(Condition::Decide, then)])
        }),
        (true, |statement| when(Condition::Decide, statement)),
        (false, |statement| Expression::For(None, 0, vec![statement])),
        (false, |statement| Expression::For(None, 2, vec![statement])),
        (true, |statement| {
            Expression::Conditional(1, Box::new(statement))
        }),
        (true, |statement| {
            Expression::LetElse(Box::new(Expression::Decide), Box::new(statement))
        }),
    ]
}

/// What happens in such a place, and after it.
fn uses() -> [Vec<Part<Expression>>; 2] {
    let is_err = |id| Box::new(Condition::Fails(local(id)));
    let neither = || Condition::And(is_err(FIRST), is_err(SECOND));
    let effects = vec![
        (true, SEND),
        (true, when(Condition::Succeeds(local(FIRST)), SEND)),
        (true, when(*is_err(FIRST), SEND)),
        (false, when(neither(), SEND)),
    ];
    let exits = [
        (true, propagate(FIRST)),
        (true, when(*is_err(FIRST), exit(local(FIRST)))),
        (false, when(neither(), exit(local(FIRST)))),
    ];
    let within = effects.iter().cloned().chain(exits).collect();
    [within, effects]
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

/// Contracts in which one bound is too narrow by one, and that allow everything else.
///
/// If the compiler accepted any wrong contract, it would also accept one of these. They give it no
/// other reason to reject the program, so that a mistake about one effect cannot hide another one.
fn too_narrow(contract: &Contract) -> Vec<Contract> {
    let mut contracts = Vec::new();
    for label in 0..LABELS {
        for is_success in [true, false] {
            let bounds = if is_success {
                contract.success
            } else {
                contract.failure
            };
            let (least, greatest) = bounds[label].range();
            let less = greatest.checked_sub(1).map(Bound::AtMost);
            let narrower = [Some(Bound::AtLeast(least + 1)), less];
            contracts.extend(narrower.into_iter().flatten().map(|bound| {
                let mut contract = Contract {
                    notation: contract.notation,
                    ..UNLIMITED
                };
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

/// Programs, each of them with whether the compiler follows every outcome in it.
#[derive(Default)]
struct Cases {
    programs: usize,
    /// Nothing instead of the flag means that the contract is wrong.
    subjects: Vec<(Option<bool>, Subject)>,
}

impl Cases {
    /// Adds a program with its narrowest contract, and with those that are wrong by one.
    fn add(&mut self, is_followed: bool, program: &Program) {
        let executions = explore(program, program.functions.len() - 1);
        assert!(executions.is_exhaustive);
        let contract = Contract::narrowest_by_outcome(&executions.all, Notation::Split);
        let subject =
            |contract| Subject::with_notation(program.clone(), contract, |_| Notation::Split);
        self.programs += 1;
        self.subjects
            .push((Some(is_followed), subject(contract.clone())));
        let invalid = too_narrow(&contract).into_iter().map(subject);
        let invalid = invalid.filter(|subject| subject.violation().is_some());
        self.subjects.extend(invalid.map(|subject| (None, subject)));
    }

    fn check(self) {
        let (is_valid, subjects): (Vec<_>, Vec<_>) = self.subjects.into_iter().unzip();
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
            "{} programs, {} contracts, {} exact ones rejected",
            self.programs,
            subjects.len(),
            rejected.count()
        );
        let accepted = is_valid.iter().zip(&decisions);
        let accepted = accepted.filter(|(is_valid, decision)| {
            is_valid.is_none() && matches!(decision, Decision::Accepted)
        });
        let (count, accepted) = (mistakes.len(), accepted.count());
        assert!(
            mistakes.is_empty(),
            "{count} mistakes, {accepted} of them are wrong contracts that were accepted\n{}",
            mistakes[0]
        );
    }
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
    let mut cases = Cases::default();
    for (is_source_followed, source) in sources() {
        for (is_followed, statements) in &statements {
            for end in ends() {
                let program = assemble(&source, statements, &end);
                cases.add(*is_followed && is_source_followed, &program);
            }
        }
    }
    cases.check();
}

/// Checks that the compiler does not rely on an outcome where it does not apply, and that no effect gets
/// lost where several ways meet.
#[test]
fn knowledge_ends_with_the_place_where_it_applies() {
    let mut cases = Cases::default();
    let [within, after] = uses();
    for (is_followed, place) in places() {
        for (is_first_followed, first) in &within {
            for (is_second_followed, second) in &after {
                for end in [local(FIRST), end(true)] {
                    let statements = [place(first.clone()), second.clone()];
                    let program = assemble(&Fallible::Call(WRITES), &statements, &end);
                    let is_followed = is_followed && *is_first_followed && *is_second_followed;
                    cases.add(is_followed, &program);
                }
            }
        }
    }
    for source in mixed_sources() {
        for after in [SECOND, FIRST].into_iter().flat_map(|id| {
            [
                when(Condition::Succeeds(local(id)), SEND),
                when(Condition::Fails(local(id)), SEND),
            ]
        }) {
            for end in ends() {
                cases.add(false, &assemble(&source, slice::from_ref(&after), &end));
            }
        }
    }
    for id in [FIRST, SECOND] {
        for end in ends() {
            let statements = [unless_guarded(id, SEND)];
            let program = assemble(&Fallible::Call(WRITES), &statements, &end);
            cases.add(false, &program);
        }
    }
    cases.check();
}

/// Conditions that depend on a result from outside of a loop and on one of the current iteration.
fn conditions_in_loops() -> Vec<Condition> {
    let mut conditions = Vec::new();
    for ids in [[FIRST, INNER], [INNER, FIRST], [INNER, SECOND]] {
        for outcomes in [[true, true], [true, false], [false, true], [false, false]] {
            let sides = || {
                let [left, right] = [0, 1].map(|index| {
                    let result = local(ids[index]);
                    Box::new(if outcomes[index] {
                        Condition::Succeeds(result)
                    } else {
                        Condition::Fails(result)
                    })
                });
                (left, right)
            };
            let (left, right) = sides();
            conditions.push(Condition::And(left, right));
            let (left, right) = sides();
            conditions.push(Condition::Or(left, right));
        }
    }
    conditions
}

/// Checks that no effect of an iteration gets lost if its conditions depend on several results.
///
/// An iteration is described on its own, so it knows nothing about the results from outside. It must
/// not take their effects for its own ones either.
#[test]
fn iterations_are_counted_with_all_of_their_effects() {
    let number = || Box::new(NUMBER);
    let uses = [None, Some(propagate(FIRST))];
    let actions = [SEND, exit(local(FIRST)), exit(end(true))];
    let others = [
        Expression::Break(None, None),
        Expression::Continue(None),
        propagate(INNER),
    ];
    let actions = actions.into_iter().chain(others);
    let actions: Vec<_> = actions
        .flat_map(|action| {
            let is_exchanged = [false, true];
            is_exchanged.map(|is_exchanged| (action.clone(), is_exchanged))
        })
        .collect();
    let both = || decide(local(FIRST), [local(SECOND), end(false)]);
    let contexts = [
        (Fallible::Call(READS), both()),
        (Fallible::Call(READS), local(SECOND)),
        (end(true), both()),
        (end(true), local(SECOND)),
    ];
    let count = Profile::current().choose(1, 4, 4);
    let programs = contexts[..count].iter().flat_map(|context| {
        let conditions = conditions_in_loops().into_iter();
        conditions.map(move |condition| (context, condition))
    });
    let mut cases = Cases::default();
    for ((source, end), condition) in programs {
        for (action, is_exchanged) in &actions {
            for after in &uses {
                let [then, otherwise] = if *is_exchanged {
                    [number(), Box::new(action.clone())]
                } else {
                    [Box::new(action.clone()), number()]
                };
                let decision = Expression::Branch(Box::new(condition.clone()), then, otherwise);
                let statements = [decision].into_iter().chain(after.clone()).collect();
                let inner = Expression::Let(
                    binding(INNER, 2),
                    Box::new(Fallible::Call(WRITES)),
                    statements,
                    number(),
                );
                let repeated = Expression::For(None, 3, vec![inner]);
                let program = assemble(source, &[repeated], end);
                cases.add(false, &program);
            }
        }
    }
    cases.check();
}
