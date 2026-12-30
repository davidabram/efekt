# The effect checker

This document is for people who change the checker. [`#[effects]`](../README.md#limit-how-often-effects-occur)
describes what it does for its users.

## What has to hold

> For every accepted graded function, every execution within the trusted boundary satisfies the
> declared contract.

Rejecting a correct contract is acceptable. Accepting a wrong one is a bug, whatever the code looks
like. [Property-based tests](property-testing.md) look for such programs, but nothing proves that there
are none.

There are four kinds of knowledge about an effect. They must not be confused:

| Knowledge | Type | Origin |
|---|---|---|
| It has no effects | `()` | `#[effects()]`, `#[emits()]`, `succeed`, `fail`, `untracked` |
| Nothing is known | `Ungraded` | Functions without `#[effects]`, methods without `#[emits]`, `from_fn` |
| Someone says so | A grade | `#[emits]`, `untracked`, `assume_grade` |
| The compiler has checked it | A grade | `#[effects]`, `check_grade` |

The type of a grade does not tell the last two apart. `Ungraded` never turns into `()`: a contract
accepts neither an ungraded operation nor an ordinary future.

## How it works

1. `flow.rs` in `efekt-macros` walks through the body once, in the order of evaluation. It wraps the
   operand of each `.await` in `recorded(operation, slot)`, which gives the slot the type of the grade.
2. It describes the control flow as calls of functions such as `after`, `either` and `can_end`. These
   are in a branch that never runs.
3. `grade/flow.rs` in `efekt` gives these functions their types. A state is a list of effects, each
   with a least and a greatest number of occurrences. `grade/count.rs` does the arithmetic.

The macro knows the order but no types, and the compiler knows the types. So everything whose order
depends on types has to be rejected.

## Rules for the control flow

**Every expression is described exactly once.** `Tracer::expression` counts them. `Expressions`, which
knows nothing about control flow, counts them too. Any difference is an error.

**Only the tracer knows what changes the control flow.** `slot`, `can_end` and `diverge` are the only
ways to describe an effect, an exit or a jump, and each of them counts as an event. Code that asks
whether something can happen in an expression compares the number of events before and after it. Do
not write a second visitor that looks for jumps: a difference between two such definitions was the
cause of the wrong order in compound assignments.

**Code after `diverge` accepts everything**, because it does not run. Call it only for an expression
that cannot complete. For the macros of the standard library, the type `Infallible` proves this, since
another macro can have the same name.

**A name does not tell what it refers to.** Macros receive names without their origin. A `break`
therefore counts for each enclosing block whose label has that name. Raw identifiers are compared
without `r#`.

**What the macro sees has to be what the compiler parses.** The compiler ignores where a fragment of a
`macro_rules!` macro ends if another macro receives it. `Parenthesize` restores the limits.

**Conditions apply to the description as well.** `#[cfg]` on a statement also removes its calls from
the description.

### Order of evaluation

| Expression | Order |
|---|---|
| `f(a, b)`, `a.f(b)`, `(a, b)`, `[a, b]`, `S { x: a, ..b }`, `a..b`, `a[b]`, `a + b`, `a == b` | As written |
| `a && b`, `a \|\| b` | `a`, then possibly `b` |
| `a = b` | `b`, then `a` |
| `a += b` and the other nine | `b`, then `a` for primitive operators, and the reverse for others |

### Loops and blocks

The operations of a loop, including those of inner loops, are added before its body. Each counts as
between 0 and unlimited, unless it has no effects. So the state is right wherever the body is left. A
`break` with the label of a block stores the state in a slot, and the state after the block joins it.

### To support another expression

1. Describe it in `Tracer::evaluate` or `Tracer::operands`, in the order of the
   [reference](https://doc.rust-lang.org/reference/expressions.html). Unknown expressions are errors.
2. If the order depends on types, use the number of events to reject what is ambiguous.
3. Add a program that runs, one with a contract that is too narrow, and one that is left in the
   middle.
4. Add the expression to the [generated programs](property-testing.md#test-another-construct).

## Rules for the types

- `Times` has no leading zeros. `Number` ensures that for every bound, also for handwritten ones.
- The least number is that of the shortest path and the greatest that of the longest one, so `either`
  uses the minimum and the maximum.
- The greatest number is checked after each operation, because it also holds for a future that is
  dropped. The least number is checked wherever the function returns.
- A label is found by its type. If a contract lists a type twice, the compiler cannot decide, which is
  an error.
- Accessors of different services are compared by name in `accessor.rs`, because Rust would choose the
  first one.

## What is trusted

| Statement | What must be true |
|---|---|
| `#[emits(...)]` | Each implementation performs these effects when its future is awaited, and nothing before |
| `untracked(future)` | The future performs no effect that a contract is about |
| `assume_grade()` | The effect has this grade |

Implementing `Planned` by hand is no way around the checker. Only the constructors and combinators create
an `Effect`, because its field is private.

`efekt::__private` and names that begin with `__efekt` belong to the generated code. Using them by hand
is not supported, and can break these rules.

Code that does not use `env` is outside of all contracts. It can open a file, or block on an effect
with an environment of its own.
