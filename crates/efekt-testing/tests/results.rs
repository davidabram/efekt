//! Tries every small way to return, match and change a `Result`, for each of its outcomes.

use efekt_testing::Program;
use efekt_testing::compiler::{Decision, Subject};
use efekt_testing::contract::{Bound, Contract, Notation};
use efekt_testing::interpreter::explore;
use efekt_testing::program::{
    Arm, CONDITIONS, CONVERSIONS, Condition, Conversion, Expression, Fallible, Handling, Operation,
    PATTERNS, Part, Pattern, SPELLED, Spelled,
};
use efekt_testing::subject::{UNLIMITED, compiler};

const READ: Expression = Expression::Operate(Operation::Read, Handling::Ignore);
const DECIDE: Condition = Condition::Decide;

/// A function that reads twice before a success, and once before an error.
fn load() -> Vec<Expression> {
    vec![
        Expression::Operate(Operation::Read, Handling::Propagate),
        READ,
    ]
}

fn construct(spelled: Spelled, is_success: bool, value: Expression) -> Fallible {
    Fallible::Construct(spelled, is_success, Box::new(value))
}

fn ok() -> Fallible {
    construct(Spelled::Short, true, Expression::Number(1))
}

fn err() -> Fallible {
    construct(Spelled::Short, false, Expression::Number(1))
}

/// The simplest results of every kind. Nothing but `load` has a different number of effects for each
/// outcome.
fn simple() -> Vec<Fallible> {
    vec![
        Fallible::Call(0),
        Fallible::Operate(Operation::Read),
        ok(),
        err(),
        construct(Spelled::Short, true, READ),
    ]
}

fn arm<T>(pattern: Pattern, body: T) -> Arm<T> {
    Arm {
        condition: None,
        pattern,
        guard: None,
        body,
    }
}

fn variant(spelled: Spelled, is_success: bool, part: Part) -> Pattern {
    Pattern::Variant(spelled, is_success, part, false)
}

/// A function that follows `load`, with the statements before its result.
fn program(statements: Vec<Expression>, result: Fallible) -> Program {
    Program {
        functions: vec![load(), statements],
        results: vec![None, Some(result)],
        parameters: Vec::new(),
        is_reversed: false,
    }
}

/// Every contract that is too narrow by one for one of the outcomes, and the narrowest right one.
///
/// Contracts whose violation is not part of an execution are left out. The right contract declares the
/// effect even if it never occurs, because a loop without iterations needs that.
fn contracts(program: &Program) -> (Subject, Vec<Subject>) {
    let subject = |contract| Subject::with_notation(program.clone(), contract, |_| Notation::Split);
    let executions = explore(program, 1);
    assert!(executions.is_exhaustive);
    let mut narrowest = Contract::narrowest_by_outcome(&executions.all, Notation::Split);
    for bounds in [&mut narrowest.success, &mut narrowest.failure] {
        if bounds[0] == Bound::Undeclared {
            bounds[0] = Bound::Exactly(0);
        }
    }
    let outcomes = [narrowest.success[0], narrowest.failure[0]];
    let narrow = outcomes
        .into_iter()
        .enumerate()
        .flat_map(|(outcome, bound)| {
            let (least, greatest) = bound.range();
            let less = greatest.checked_sub(1).map(Bound::AtMost);
            [less, Some(Bound::AtLeast(least + 1))]
                .into_iter()
                .flatten()
                .map(move |bound| (outcome, bound))
        });
    let narrow = narrow.map(|(outcome, bound)| {
        let mut contract = Contract {
            notation: Notation::Split,
            ..UNLIMITED
        };
        let bounds = [&mut contract.success, &mut contract.failure];
        for (index, bounds) in bounds.into_iter().enumerate() {
            if index == outcome {
                bounds[0] = bound;
            }
        }
        subject(contract)
    });
    let narrow = narrow.filter(|subject| subject.violation().is_some());
    (subject(narrowest), narrow.collect())
}

/// Checks that contracts that are too narrow are rejected. If the outcomes are always known, the right
/// contract also has to be accepted.
fn check(programs: impl IntoIterator<Item = (bool, Program)>) {
    let subjects = programs.into_iter().flat_map(|(is_known, program)| {
        let (right, narrow) = contracts(&program);
        let right = is_known.then_some((right, true));
        let narrow = narrow.into_iter().map(|subject| (subject, false));
        right.into_iter().chain(narrow)
    });
    compare(subjects);
}

/// Compiles functions, and compares the decisions with the expected ones.
fn compare(subjects: impl IntoIterator<Item = (Subject, bool)>) {
    let (subjects, expected): (Vec<_>, Vec<_>) = subjects.into_iter().unzip();
    let compiler = compiler(env!("CARGO_TARGET_TMPDIR"));
    let decisions = compiler.check(&subjects);
    let decisions = decisions.unwrap_or_else(|failure| panic!("{failure}"));
    let accepted = expected.iter().filter(|is_accepted| **is_accepted).count();
    println!("{} programs, {accepted} of them are right", subjects.len());
    let results = subjects.iter().zip(expected).zip(&decisions);
    let mistakes = results.filter(|((_, is_accepted), decision)| match decision {
        Decision::Accepted => !is_accepted,
        Decision::Rejected(_) => *is_accepted,
        Decision::Undecided(_) | Decision::Invalid(_) => true,
    });
    let mistakes = mistakes.map(|((subject, _), decision)| {
        let violation = subject.violation();
        format!(
            "{}// {decision:?}, violated by {violation:?}\n",
            subject.source()
        )
    });
    let mistakes: Vec<_> = mistakes.collect();
    assert!(
        mistakes.is_empty(),
        "{} mistakes\n{}",
        mistakes.len(),
        mistakes[0]
    );
}

/// Every place from which a result can be returned.
fn returned(result: &Fallible) -> Vec<Program> {
    let exit = |result: &Fallible| Expression::Exit(Box::new(result.clone()));
    let early = Expression::Branch(
        Box::new(DECIDE),
        Box::new(exit(result)),
        Box::new(Expression::Number(0)),
    );
    vec![
        program(Vec::new(), result.clone()),
        program(vec![early], ok()),
        program(vec![READ], Fallible::Leave(Box::new(exit(result)))),
        program(
            Vec::new(),
            Fallible::Block(vec![READ], Box::new(result.clone())),
        ),
    ]
}

#[test]
fn a_returned_result_keeps_its_outcomes() {
    let mut results: Vec<_> = simple().into_iter().map(|result| (true, result)).collect();
    for first in simple() {
        for second in simple() {
            let parts = || {
                let [first, second] = [&first, &second].map(|part| Box::new(part.clone()));
                (Box::new(DECIDE), first, second)
            };
            let (condition, then, otherwise) = parts();
            results.push((true, Fallible::If(condition, then, otherwise)));
            let (condition, then, otherwise) = parts();
            results.push((false, Fallible::Early(condition, then, otherwise)));
        }
    }
    check(results.iter().flat_map(|(is_known, result)| {
        let programs = returned(result).into_iter();
        programs.map(|program| (*is_known, program))
    }));
}

/// Another spelling can refer to anything, so it only has to be safe.
#[test]
fn every_spelling_of_a_variant_is_safe() {
    let mut programs = Vec::new();
    for spelled in SPELLED {
        let is_known = matches!(
            spelled,
            Spelled::Short | Spelled::Enum | Spelled::Core | Spelled::Std
        );
        for is_success in [true, false] {
            for value in [Expression::Number(1), READ] {
                let programs_of_value = returned(&construct(spelled, is_success, value));
                let programs_of_value = programs_of_value.into_iter();
                programs.extend(programs_of_value.map(|program| (is_known, program)));
            }
        }
    }
    for spelled in &SPELLED[..PATTERNS] {
        let is_known = !matches!(spelled, Spelled::Alias | Spelled::Renamed);
        for is_success in [true, false] {
            for (first, second) in [(ok(), err()), (err(), ok())] {
                let arms = vec![
                    arm(variant(*spelled, is_success, Part::Any), first),
                    arm(variant(*spelled, !is_success, Part::Any), second),
                ];
                let result = Fallible::Match(Box::new(Fallible::Call(0)), arms);
                programs.push((is_known, program(Vec::new(), result)));
            }
        }
    }
    check(programs);
}

/// Every `match` with up to three arms, which can have a guard, a small range or a name.
#[test]
fn every_arm_is_reached_by_the_right_outcomes() {
    let bodies = || [ok(), err(), Fallible::Operate(Operation::Read)];
    let mut programs = Vec::new();
    let short = |is_success, part| variant(Spelled::Short, is_success, part);
    for value in simple() {
        for first in bodies() {
            for second in bodies() {
                for is_success in [true, false] {
                    for last in [short(!is_success, Part::Bound), Pattern::Any] {
                        let arms = vec![
                            arm(short(is_success, Part::Any), first.clone()),
                            arm(last, second.clone()),
                        ];
                        let result = Fallible::Match(Box::new(value.clone()), arms);
                        programs.push((true, program(Vec::new(), result)));
                    }
                    let mut arms = vec![
                        arm(short(is_success, Part::Any), first.clone()),
                        arm(short(is_success, Part::Bound), second.clone()),
                        arm(Pattern::Any, Fallible::Operate(Operation::Read)),
                    ];
                    arms[0].guard = Some(Expression::Decide);
                    let guarded = Fallible::Match(Box::new(value.clone()), arms.clone());
                    arms[0] = arm(short(is_success, Part::Few), first.clone());
                    let ranged = Fallible::Match(Box::new(value.clone()), arms.clone());
                    arms[0] = arm(Pattern::Name, first.clone());
                    arms[0].guard = Some(Expression::Decide);
                    let named = Fallible::Match(Box::new(value.clone()), arms.clone());
                    arms[0] = arm(short(is_success, Part::Constant), first.clone());
                    let constant = Fallible::Match(Box::new(value.clone()), arms.clone());
                    let matches = [guarded, ranged, named, constant];
                    programs.extend(matches.map(|result| (false, program(Vec::new(), result))));
                    for condition in 0..CONDITIONS.len() {
                        arms[0] = arm(short(is_success, Part::Any), first.clone());
                        arms[0].condition = Some(condition);
                        let result = Fallible::Match(Box::new(value.clone()), arms.clone());
                        programs.push((false, program(Vec::new(), result)));
                    }
                }
            }
        }
        for pattern in [Pattern::Either, Pattern::Any, Pattern::Name] {
            for body in bodies() {
                let result = Fallible::Match(Box::new(value.clone()), vec![arm(pattern, body)]);
                programs.push((false, program(Vec::new(), result)));
            }
        }
    }
    check(programs);
}

/// `if let`, `let .. else`, `?` and a `match` that has no result.
#[test]
fn every_test_of_a_result_separates_the_outcomes() {
    let mut programs = Vec::new();
    let short = |is_success| variant(Spelled::Short, is_success, Part::Any);
    for value in simple() {
        let value = || Box::new(value.clone());
        programs.push((true, program(vec![Expression::Propagate(value())], ok())));
        programs.push((
            true,
            program(vec![Expression::Ignore(value()), READ], err()),
        ));
        for is_success in [true, false] {
            for part in [Part::Any, Part::Few, Part::Constant] {
                let is_known = part == Part::Any;
                let condition =
                    Condition::Matches(variant(Spelled::Short, is_success, part), *value());
                for (then, otherwise) in [(ok(), err()), (err(), ok()), (ok(), Fallible::Call(0))] {
                    let result = Fallible::If(
                        Box::new(condition.clone()),
                        Box::new(then),
                        Box::new(otherwise),
                    );
                    programs.push((is_known, program(Vec::new(), result)));
                }
                let alone = Expression::Branch(
                    Box::new(condition),
                    Box::new(READ),
                    Box::new(Expression::Number(0)),
                );
                for last in [ok(), err()] {
                    programs.push((is_known, program(vec![alone.clone()], last.clone())));
                    for alternative in [ok(), err(), Fallible::Operate(Operation::Read)] {
                        let require = Expression::Require(
                            Spelled::Short,
                            is_success,
                            part,
                            value(),
                            Box::new(alternative),
                        );
                        programs.push((is_known, program(vec![require], last.clone())));
                    }
                }
            }
            for last in [ok(), err()] {
                let arms = vec![
                    arm(short(is_success), READ),
                    arm(
                        Pattern::Any,
                        Expression::Return(!is_success, Box::new(READ)),
                    ),
                ];
                let judge = Expression::Judge(value(), arms);
                programs.push((true, program(vec![judge], last)));
            }
        }
    }
    check(programs);
}

/// Methods of `Result`, functions and macros that keep, change or exchange the outcome.
#[test]
fn every_conversion_is_safe() {
    let mut programs = Vec::new();
    for conversion in CONVERSIONS {
        let is_known = matches!(
            conversion,
            Conversion::Map | Conversion::MapErr | Conversion::Inspect
        );
        for value in simple() {
            let converted = Fallible::Convert(conversion, Box::new(value));
            let all = returned(&converted).into_iter();
            programs.extend(all.map(|program| (is_known, program)));
            let propagate = Expression::Propagate(Box::new(converted.clone()));
            programs.push((is_known, program(vec![propagate, READ], ok())));
            for second in CONVERSIONS {
                let twice = Fallible::Convert(second, Box::new(converted.clone()));
                programs.push((false, program(Vec::new(), twice)));
            }
        }
    }
    check(programs);
}

/// If the compiler cannot tell the outcomes apart, each of them needs to allow what the other one does,
/// and nothing else. The arguments of a macro cannot contain an operation.
#[test]
fn a_result_without_a_known_outcome_can_have_both() {
    let mut results = Vec::new();
    for value in simple() {
        for conversion in &CONVERSIONS[3..] {
            let is_macro = matches!(conversion, Conversion::Macro | Conversion::Braces);
            if !is_macro || [ok(), err()].contains(&value) {
                results.push(Fallible::Convert(*conversion, Box::new(value.clone())));
            }
        }
        for second in simple() {
            let [first, second] = [value.clone(), second].map(Box::new);
            results.push(Fallible::Early(Box::new(DECIDE), first, second));
        }
    }
    for spelled in [Spelled::Alias, Spelled::Renamed, Spelled::Function] {
        results.extend([true, false].map(|is_success| construct(spelled, is_success, READ)));
    }
    compare(results.iter().flat_map(returned).map(|program| {
        let contract = Contract {
            notation: Notation::Split,
            ..Contract::narrowest(&explore(&program, 1).all)
        };
        let subject = Subject::with_notation(program, contract, |_| Notation::Split);
        (subject, true)
    }));
}

/// A variable can change before it is returned.
#[test]
fn a_stored_result_is_safe() {
    let mut programs = Vec::new();
    for value in simple() {
        for other in simple() {
            let replace = Expression::Replace(Box::new(other.clone()));
            let sometimes = Expression::Branch(
                Box::new(DECIDE),
                Box::new(replace.clone()),
                Box::new(Expression::Number(0)),
            );
            let uses = [
                Fallible::Stored,
                Fallible::Match(
                    Box::new(Fallible::Stored),
                    vec![
                        arm(variant(Spelled::Short, true, Part::Any), ok()),
                        arm(Pattern::Any, other.clone()),
                    ],
                ),
            ];
            for result in uses {
                for statements in [
                    Vec::new(),
                    vec![READ],
                    vec![replace.clone()],
                    vec![sometimes.clone()],
                ] {
                    let store = Fallible::Store(
                        Box::new(value.clone()),
                        statements,
                        Box::new(result.clone()),
                    );
                    programs.push((false, program(Vec::new(), store)));
                }
            }
        }
    }
    check(programs);
}

/// The iterations before an error are not those before a success.
#[test]
fn loops_that_end_with_an_error_are_counted_for_each_outcome() {
    let mut programs = Vec::new();
    let exits = |is_success| {
        let value = Box::new(Expression::Number(1));
        Expression::Return(is_success, value)
    };
    let jumps = [
        Expression::Break(None, None),
        Expression::Continue(None),
        exits(true),
        exits(false),
    ];
    let arms = |first: &Expression, second: &Expression| {
        vec![
            arm(variant(Spelled::Short, true, Part::Any), first.clone()),
            arm(variant(Spelled::Short, false, Part::Any), second.clone()),
        ]
    };
    let nothing = [Expression::Number(0)];
    let ends: Vec<_> = jumps.iter().chain(&nothing).collect();
    for count in 0..4 {
        for value in [Fallible::Call(0), Fallible::Operate(Operation::Read)] {
            for last in [ok(), err(), Fallible::Call(0)] {
                let body = vec![Expression::Propagate(Box::new(value.clone()))];
                let repeat = Expression::For(None, count, body);
                programs.push((true, program(vec![repeat], last.clone())));
                for first in &ends {
                    for second in &ends {
                        let condition = Condition::Matches(
                            variant(Spelled::Short, true, Part::Any),
                            value.clone(),
                        );
                        let branch = Expression::Branch(
                            Box::new(condition),
                            Box::new((*first).clone()),
                            Box::new((*second).clone()),
                        );
                        let judge = Expression::Judge(Box::new(value.clone()), arms(first, second));
                        for body in [branch, judge] {
                            let repeat = Expression::For(None, count, vec![body]);
                            programs.push((false, program(vec![repeat], last.clone())));
                        }
                    }
                }
                for jump in &jumps {
                    let require = Expression::Require(
                        Spelled::Short,
                        true,
                        Part::Any,
                        Box::new(value.clone()),
                        Box::new(Fallible::Leave(Box::new(jump.clone()))),
                    );
                    let repeat = Expression::For(None, count, vec![require]);
                    programs.push((false, program(vec![repeat], last.clone())));
                }
            }
        }
    }
    check(programs);
}
