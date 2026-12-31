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
   The result is a small tree of `Steps`: operations, exits, jumps, branches, blocks and loops.
2. `flow/iterations.rs` finds out how often a `for` runs its body, and wraps the iterator in
   `counted(iterator, slot)`. `flow/outcomes.rs` finds out whether a value is `Ok` or `Err`.
3. `flow/steps.rs` describes the tree as calls of functions such as `after`, `either` and `can_end`.
   These are in a branch that never runs.
4. `grade/flow.rs`, `grade/outcome.rs` and `grade/iteration.rs` in `efekt` give these functions their
   types. A state is a list of effects, each with a least and a greatest number of occurrences.
   `grade/count.rs` does the arithmetic.

The macro knows the order but no types, and the compiler knows the types. So everything whose order
depends on types has to be rejected.

## Rules for the control flow

**Every expression is described exactly once.** `Tracer::expression` counts them. `Expressions`, which
knows nothing about control flow, counts them too. Any difference is an error.

**Only the tracer knows what changes the control flow.** Everything else asks the `Steps`, for example
`depend_on_order` whether one of two operands might not complete. Do not write a second visitor that
looks for jumps in the source: a difference between two such definitions was the cause of the wrong
order in compound assignments.

**Code after `Diverge` accepts everything**, because it does not run. Use it only for an expression
that cannot complete. For the macros of the standard library, the type `Infallible` proves this, since
another macro can have the same name.

**Unreachable is not zero.** `Unreachable` is the neutral element of `either`, so a branch that leaves
the function does not lower the least number of the other one. A state without effects does. No rule may
turn one into the other.

**A name does not tell what it refers to.** Macros receive names without their origin. A `break`
therefore counts for each enclosing block whose label has that name. Raw identifiers are compared
without `r#`. If the meaning of a name matters, as for `Ok`, the generated code has to prove it.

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

The types decide about the last row. If it matters, `AnyOrder` describes both orders and joins them, so
the contract has to hold for each. This doubles the description, which is why three of them within each
other are the limit. It matters if one operand might not complete, even if the other one has no effect:
in `a[break 'block 1] += f(panic!())`, only one order reaches the code after the block.

### Blocks and conditions

A `break` with the label of a block stores the state in a slot, and the state after the block joins it.

A condition has two states, one if it is true and one if it is false. That is why
`if ready && load_user(id).await.is_ok()` has loaded a user in the first branch. `&&`, `||`, `!`,
parentheses, `true` and `false` pass these states on. All other conditions have the same state twice.

### Loops

For `n` iterations, each of which adds between `a` and `b` occurrences to a state between `least` and
`greatest`:

| State | Least | Greatest |
|---|---|---|
| Anywhere in the body, `within` | `least` | `greatest + (n - 1) * b` |
| After all iterations, `completed` | `least + n * a` | `greatest + n * b` |
| If the number is not known | `least` | `greatest`, or unlimited if `b` is not 0 |

The first row holds for every iteration, so the budget is checked on every prefix, and each `break`, `?`
and `return` is an exit from any iteration. A `break` joins the state after the loop, which for a `loop`
is the only one. The state after a `while` is the one in which the condition is false.

`a` and `b` have to be known before the body is described. So there are two descriptions:

1. *A single iteration*, which starts with zero and ends at the end of the body or at a `continue`. It
   does not compare anything with the contract, because the numbers are not those of the function. If an
   iteration cannot end like this, it is unreachable: then nothing follows the first one.
2. *The loop itself*, with the states of the table and all checks.

The single iterations of all nested loops come first, the innermost one at the very beginning, so that
each is described once per loop around it. The description grows with the square of the depth, and not
exponentially. Loops without a jump need only the numbers of the inner loops, and grow linearly.

A single iteration of a loop that cannot be reached also starts as unreachable. This is only known for
the outermost loop, because the inner ones are described before it. Hence the rule that an effect in an
inner loop that never runs has to be declared.

### Numbers of iterations

`Count::of` accepts what is known without types, and the types confirm the rest:

- **Literals.** The macro calculates `end - start`, plus one for `..=`, or nothing if this is negative.
  `counted` accepts only `Range` and `RangeInclusive` of a primitive integer, since a macro could give
  the literals another meaning. The greatest literal has to fit into the integer: with
  `#![allow(overflowing_literals)]`, `0..300` is a loop with 44 iterations if the type is `u8`.
- **Constants.** A name can be a constant or a variable. A name that no pattern, parameter and generic
  parameter of the function introduces cannot be a variable. The macro copies the limits into a `const`
  next to the loop, where a variable would be an error. Conventions such as capital letters do not
  matter. The digits of the constant are the parameters of a type. Ten digits are the limit, and
  greater numbers count as unknown.
- **Arrays.** `counted` accepts `[T; N]` for the elements that the macro sees. An array whose elements
  have a `#[cfg]` is unknown.

At least one limit has to contain a literal. Otherwise, the macro would have to guess that
`FIRST..LAST` is a range of integers, and could reject one of characters.

Multiplication is the usual one with pencil and paper: one digit after the other, with a carry. So the
work grows with the number of digits, and there is no overflow. `0 * unlimited` is 0.

### To support another expression

1. Describe it in `Tracer::evaluate` or `Tracer::operands`, in the order of the
   [reference](https://doc.rust-lang.org/reference/expressions.html). Unknown expressions are errors.
2. If the order depends on types, describe every order with `AnyOrder`.
3. If its value can be a `Result` with a known outcome, describe it in `Tracer::result` as well. Without
   that, both outcomes are possible, which is safe.
4. Add a program that runs, one with a contract that is too narrow, and one that is left in the
   middle.
5. Add the expression to the [generated programs](property-testing.md#test-another-construct).

## Contracts that depend on the outcome

```rust,ignore
#[effects(on_ok(Read = exactly(4)), on_err(Read = between(1, 4)))]
```

Every bound has a part for a success, a part for an error, and the whole range:

| Bound | Success | Error | Whole |
|---|---|---|---|
| `Exactly<N>` and the others | Itself | Itself | Itself |
| `OnOutcome<S, F>` | `S` | `F` | From the smaller least to the greater greatest number |

`on_ok(..)` and `on_err(..)` become one `OnOutcome` for each label, with `Exactly<Times<0>>` for a group
that does not list it. A contract without groups has the same type as before. The rules above only use
the whole range, so they are right for both kinds of contracts without knowing about outcomes.

### Composition

`s` is a state, and `g` and `h` are grades. "Or" means `either`:

| Code | Afterwards | Exits |
|---|---|---|
| `g.await` | `s` + the whole `g` | |
| `g.await?` | `s + g.success` | `s + g.error`, with an error |
| `match g.await { Ok(..) => a, Err(..) => b }` | `a` after `s + g.success`, or `b` after `s + g.error` | |

| Grade | Success | Error |
|---|---|---|
| `AndThen<G, H>`, of `and_then` and `zip` | `g.success + h.success` | `g.error`, or `g.success + h.error` |
| `OrElse<G, H>`, of `or_else` | `g.success`, or `g.error + h.success` | `g.error + h.error` |
| `Then<G, H>`, `Optional<G>` | The whole range | The whole range |

`succeed` and `fail` have the grade `()`, which existing signatures state. So the compiler does not know
that `succeed(..).or_else(..)` never runs the second part.

In a loop, another iteration only follows after a success of each `?`. The description of a single
iteration therefore continues with `succeeded`, and the loop itself has the error as an exit from any
iteration. Four times `load().await?` are `exactly(4 * n)` for a success, whatever `load` does before an
error.

### Exits

| How the function ends | What must hold |
|---|---|
| With `Ok` | The bound for a success |
| With `Err`, or with `?` | The bound for an error |
| With a value whose outcome is not known | Both |
| It panics, loops forever, waits, or its future is dropped | At any time, the greater one of both upper limits |
| Its future is dropped before it is polled | Nothing has occurred |

The outcome is not known before the end, so no operation can be checked against one of them alone.
Dropping a future is not an outcome. There is no way to state a lower limit for it.

An outcome without an exit has nothing to fulfill: a function that always returns `Err` can promise
anything about successes. That is right, since there are none, but it is not the same as promising zero.
Callers continue with what the contract says.

A contract without groups uses `can_end` and `after`. Only if a bound depends on the outcome, or a `?`
follows, is there a state for each of them.

### Which outcomes are known

`Tracer::result` follows an expression whose value is a `Result`, and tells a `Sink` about each outcome:
the function returns it, a `?` propagates it, or a pattern tests it. An `.await` has both, `Ok(..)` and
`Err(..)` have one. Parentheses, blocks, `if`, `match` and references pass them on, and so do `map`,
`map_err`, `inspect` and `inspect_err`. **For everything else, both are possible at the same time.** This is
always right, so a new expression can only be too careful.

Three things look obvious and are not:

- **`Ok` and `Err` are names.** An import, a function or a constant can have them. A constant at the
  beginning of the block, where the names mean the same, contains
  `assert!(matches!(Result::Ok(()), Ok(_)))`. If it does not hold, that is an error and not a reason to
  continue with both. Functions without groups need no such check, because the type of an operation is
  enough for `?`.
- **`Ok(limit)` only matches some values** if `limit` is a constant. Such a name counts as a variable if
  `let limit @ _ = ();` compiles. Names that begin with a capital letter always count as constants, and
  guards as something that might be false.
- **`.map(..)` can be a method of a trait.** The own methods of `Result` come before those of any trait,
  but only for a `Result` by value. A trait for `&Result` can define a `map` that turns an error into a
  success. So results that can be references do not count.

A result in a variable has no known outcome. That would need a state for each variable and outcome, and
the macro does not know whether another statement changes the variable or shadows it with a pattern that
contains a constant. `Ok(result?)` instead of `result` is precise.

`#[emits]` has no groups. It says how often a method attempts an effect, which includes failures.

### Compatibility

- Contracts, `grade!` and signatures without groups mean the same and have the same types.
- `Then<G, Optional<H>>` still exists, but `and_then`, `or_else` and `zip` no longer return it. A signature
  that spells it out has to name `AndThen<G, H>` or `OrElse<G, H>`, or use `check_grade`.
- `check_grade` compares each outcome. `exactly(2)` is good enough for `on_ok(.. = exactly(2))` and
  `on_err(.. = between(1, 2))`. The other direction is an error, because nobody checks it: a contract never
  becomes stronger.
- `Bound` is sealed. A bound of another crate could claim a range that does not cover its parts.

### Why outcomes are not represented differently

| Alternative | Why it was not chosen |
|---|---|
| Two contracts for each effect | Another associated type in every signature, and all labels twice |
| Two states for the whole function | Every operation twice, although only its end and `?` need it |
| Every path on its own | Exponential |
| Only the names `Ok` and `Err` | Accepts wrong contracts |
| A more precise grade for `succeed` and `fail` | It would not be `()`, which existing signatures state |
| A different upper limit until the end | Nobody knows the outcome, so it can only be the greater one |

## Rules for the types

- `Times` has no leading zeros. `Number` ensures that for every bound, also for handwritten ones.
- The least number is that of the shortest path and the greatest that of the longest one, so `either`
  uses the minimum and the maximum.
- The greatest number is checked after each operation, because it also holds for a future that is
  dropped. The least number is checked wherever the function returns, and for a contract with outcomes
  the greatest one as well.
- A label is found by its type. If a contract lists a type twice, the compiler cannot decide, which is
  an error.
- Accessors of different services are compared by name in `accessor.rs`, because Rust would choose the
  first one.

## Why not something else

| Alternative | Why it was not chosen |
|---|---|
| Describe the body `N` times | The work grows with `N`, and the names of the types with it |
| Halve `N` again and again | Needs a description of the body for each power of two, or two passes anyway |
| `const N: usize` in the state | Calculations with generic constants need an unstable feature |
| Counters in associated constants | Errors appear only when code is generated, not in `cargo check` or for generic functions |
| Binary digits | The same work, but nobody can read `B1<B0<B1>>` in a message |
| Every path on its own | Precise for conditions that depend on each other, but exponential |
| Remember equal conditions | A condition can have another value the second time. Only the compiler knows whether it can |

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
