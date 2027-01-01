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
   `counted(iterator, slot)`. `flow/outcomes.rs` finds out whether a value is `Ok` or `Err`, and
   `flow/bindings.rs` which variable holds which result. `flow/steps.rs` defines the tree.
3. `flow/description.rs` describes the tree as calls of functions such as `attempt`, `either` and
   `can_end`. These are in a branch that never runs. `flow/situation.rs` is what is known about stored
   results at a place, and `flow/joins.rs` what is left of it where several ways meet.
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
iteration therefore continues with the state after a success, and the loop itself has the error as an exit
from any iteration. Four times `load().await?` are `exactly(4 * n)` for a success, whatever `load` does before an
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

A contract without groups uses `can_end`, and `after` for an operation without a `?`. Only if a bound
depends on the outcome, or a `?` follows, is there a state for each of them. If the bounds of an operation
are the same for both, the compiler calculates only one state, and uses it twice.

### Contracts without groups

`Read = at_most(4)` means the same as `on_ok(Read = at_most(4)), on_err(Read = at_most(4))`, so both have to be
accepted for the same functions:

```rust,ignore
let result = load_batch().await;             // reads four times, or only once if it fails
if result.is_err() { load_user().await; }    // reads a second time if it fails
result
```

There are two independent questions. The contract only decides what the end of the function is compared with:
`can_end`, or `can_succeed` and `can_fail`. Whether outcomes have to be followed depends on the body. That has
a cost, and most functions would gain nothing. So `Tracer` begins without it, and only finds out whether an
outcome **decides** about anything:

- a branch with an effect or a jump after `match`, `if let`, `let … else`, `while let`, `is_ok()`, `is_err()`
  or `matches!`, if the value is an operation or a variable with the result of one
- a `?` after `Ok(..)` or `Err(..)`

If so, it describes the function again, in the same way as one with groups. The first description relies on
names that nobody has proven, so it is never used in this case. Otherwise, the first one is complete: if
branches only calculate or write to the log, their states are the same for both outcomes. `?` after an
operation or a variable needs no name, so functions with nothing else remain as they are.

There is one difference to a function with groups. A returned `Ok(..)` or `Err(..)` has to fulfill the same
bounds, so nothing relies on these names. They can belong to a function of a library. A returned variable is
still followed, because its outcome can tell something about another result.

### Which outcomes are known

`Tracer::result` follows an expression whose value is a `Result`, and tells a `Sink` about each outcome:
the function returns it, a `?` propagates it, or a pattern tests it. An `.await` has both, `Ok(..)` and
`Err(..)` have one. Parentheses, blocks, `if`, `match` and references pass them on, and so do `map`,
`map_err`, `inspect` and `inspect_err`. **For everything else, both are possible at the same time.** This is
always right, so a new expression can only be too careful.

These things look obvious and are not:

- **`Ok` and `Err` are names.** An import, a function or a constant can have them. A constant at the
  beginning of the block, where the names mean the same, contains
  `assert!(matches!(Result::Ok(()), Ok(_)))`. If it does not hold, that is an error and not a reason to
  continue with both. Functions without groups need such a check
  only if an outcome decides, because the type of an operation is enough for `?`.
- **`Ok(limit)` only matches some values** if `limit` is a constant. Such a name counts as a variable if
  `let limit @ _ = ();` compiles. Names that begin with a capital letter always count as constants, and
  guards as something that might be false.
- **`.map(..)` can be a method of a trait.** The own methods of `Result` come before those of any trait,
  but only for a `Result` by value. A trait for `&Result` can define a `map` that turns an error into a
  success. So results that can be references do not count.

`#[emits]` has no groups. It says how often a method attempts an effect, which includes failures.

## Results in variables

```rust,ignore
let first = load_batch(0).await;
let second = load_batch(4).await;
first?;
second
```

> Observing an existing outcome never emits another effect.

The effects of an operation occur once, where it is awaited. What a later `?` adds is not an effect but
knowledge: it rules out one of the two ranges that were possible before.

### Effects of an open outcome

As long as nobody knows the outcome, both ranges are kept apart from the current state, as a **pair**. The
number of occurrences so far is the sum of the state and one side of each pair:

```text
state + (success1 or failure1) + (success2 or failure2)
```

- An operation adds to the state, or creates another pair. Pairs do not change after that. So whatever
  happens between an operation and the inspection of its result counts exactly once.
- Whoever learns an outcome adds that side to the state. Nothing is ever subtracted from a joined range.
- A check adds the joined pairs, because any combination is possible: the budget after each operation, and
  the end of the function for every outcome that is still open.
- Each pair is independent of the others, so `n` results need `n` pairs and not `2^n` states.

`first` and `other` have the same outcome after `let other = first;`. So results and pairs refer to a
number that stands for their common **outcome**, and a result can also have the opposite one. An outcome
never changes. What is known about it stays true wherever the function continues from there, also in a
loop.

### Where ways meet

After `if first.is_ok() { … }`, the function continues after different effects for each outcome. If all ways
differ in what they know about a single result that matters later, their effects become a pair of its
outcome. That keeps the connection between the outcome and everything that depends on it. The same happens
if no way knows the outcome, but the effects of one of them depend on it, as in
`if verbose { if first.is_err() { … } }`. In all other cases, the states are joined with `either` as always.

- Only one outcome can receive the effects, because a pair depends on a single one. If another outcome was
  open only on some of the ways, its effects count with both ranges from then on.
- A result that two ways define differently, as in `match first { Ok(_) => Ok(1), Err(_) => Err(()) }`, has
  the outcome of `first`, or the opposite one. If it is not always the same, the ways can still exclude
  combinations, which are recorded as **conflicts**: an error of `other` might rule out a success of
  `first`.
- A way that is certainly never reached takes no part. But the macro does not always know: whether a place is
  reached can depend on a `#[cfg]` or on the number of iterations of a loop. So the state of such a place is
  `Unreachable`, even if it contains no effects because all of them are in pairs. Code that never runs
  then needs no declaration, whether it stores results or not.
- A pair must not disappear within a block, loop or `#[cfg]` if something after it still needs the pair.
- A `break` out of a labeled block, and a loop, continue with the pairs from before. Whatever depends on an
  outcome inside counts for both after it.
- A statement with a `#[cfg]` is described as a whole if it depends on an outcome, so that its steps know what
  others in it have found out. After it, nothing that was learned in it is known, because the macro does not
  know whether the compiler has removed it.
- An inspection on which nothing depends, as in `if let Err(error) = &result { warn!("{error}"); }`, is left
  out. Otherwise, it would count as the next use of its result, and a message in the log could decide which
  outcome receives the effects.
- A value that decides, as in `if let Ok(_) = …`, is like such a block if several ways lead to its outcome:
  `if ready { … load().await } else { Err(1) }`. If there is only one, as in `Ok(result?)` or in
  `{ let other = load().await; other }`, it is a condition like `is_ok()`, and nothing gets lost.
- A single iteration knows nothing about the results from before the loop. So the ways of a condition like
  `own.is_err() && before.is_err()` can differ in whether they know `before` at all, and need a new pair
  where they meet, although the condition itself has no effects. An earlier version forgot that pair. The
  name of its variables then belonged to a pair from outside of the loop, and the effects of the iteration
  were lost. Now, no number is used both in an iteration and around the loop, so such a mistake is an error
  of the compiler. The macro also checks that nothing changes the state without a statement.

### Which variable

What identifies a variable is the place where it is introduced. `Bindings` keeps the names of all scopes in
order: those of patterns, parameters, items and imports. A name refers to the innermost one, whatever that
is. Something that can introduce names which the macro does not see, such as a glob import, a macro as
a pattern, or an item with an attribute that is not known, hides all names.

One thing remains that only Rust can decide. With `macro_rules!`, two variables can both look like `result`
and still be different. If a function has several names that look the same, the variable gets a
**companion**, a second variable of a type `Companion<N>` that is introduced right next to it. The name of
the companion has the origin of the name of the variable. Each use of `result` then also uses the companion,
again with the origin of that name. If Rust thinks of another variable, it finds the companion of the
other one, or none. That is an error, and never a wrong decision.

The `Debug` output of a span contains a hint which macro has written a name. It only decides whether to
follow the variable. If the hint is missing or wrong, a correct contract might be rejected.

The compiler confirms the rest as well, each with a function in `stored.rs`:

- The value is a `Result`, or a shared reference to one, so it has a single outcome as long as it exists.
- `is_ok`, `is_err` and `map` are the methods of `Result`, and not those of a trait in scope.
- `matches!` is the macro of the standard library.
- The pattern matches as it looks, see `Ok(limit)` above.

These functions only appear if somebody looks at a variable. A function that stores a result and never
does so has the same description as one without variables.

### What ends the knowledge

`mut`, a declaration without a value, a tuple or a struct around the result, `&mut`, `clone()` and all
methods that are not listed above. The result is then unknown for both outcomes. **Its effects remain**: they
are part of the state from the start, so no rule can remove them by accident.

Not followed, although it would be right:

| Code | What counts instead |
|---|---|
| `let is_ok = result.is_ok();` | Either value, as for every `bool` in a variable |
| `load().await.is_ok()` | Either value |
| `if first.is_ok() { second = … load().await }`, if both are used later | The operation with either outcome |
| `for … { if result.is_ok() { … } }`, about the effects of the loop after it | Those of any iteration |
| `'a: { … break 'a … if result.is_ok() { … } }`, about the effects of the block after it | Those of both outcomes |
| `matches!(result, Ok(_) if …)` | Either value |
| A variable that `#[cfg]` might shadow, or a macro might have introduced | Either outcome |
| `match result { result => … }`, because a pattern has no place for a second companion | Either outcome |

[`limitation_stored_outcomes.rs`](../crates/efekt/tests/ui/limitation_stored_outcomes.rs) contains these
programs, so that a change of this list is noticed.

### Why results are not represented differently

| Alternative | Why it was not chosen |
|---|---|
| Subtract the joined range at the inspection, and add the right one | Wrong: `between(1, 4)` minus `between(1, 4)` is not zero |
| Keep the state before the operation, and describe the code after it for each outcome | Exact, but `2^n` for `n` results |
| A witness in the program, such as a type parameter of `Result` or a wrapper | Changes the types of the user, and the drop order |
| A witness only in the description, whose type is the outcome | The companions are one. It proves which variable is meant. But a type is the same in both branches of an `if`, so it cannot tell what a branch knows |
| A control flow graph with variables in SSA form | Needs the resolution of all names, and a second description of the order of evaluation |
| Substitute the expression for the variable | Would perform the operation later or twice |

The pairs defer the decision between two ranges until the outcome is known, and keep what is known about
outcomes apart from the names of variables. The ranges are types, so nothing here calculates numbers in the macro. A future bound such as
`exactly(items.len())` would be another kind of bound, and the pairs would contain it like any other.

### Compatibility

- Contracts, `grade!` and signatures without groups mean the same and have the same types.
- `Then<G, Optional<H>>` still exists, but `and_then`, `or_else` and `zip` no longer return it. A signature
  that spells it out has to name `AndThen<G, H>` or `OrElse<G, H>`, or use `check_grade`. The documentation of
  `ThenOptional` has an example for each. Nothing converts one into the other, since the old type does not
  tell what happened before an error, and a deprecation would also concern signatures that are still right.
- `check_grade` compares each outcome. `exactly(2)` is good enough for `on_ok(.. = exactly(2))` and
  `on_err(.. = between(1, 2))`. The other direction is an error, because nobody checks it: a contract never
  becomes stronger.
- Contracts that were accepted before results in variables were followed still are, with an exception. Names
  that look like something else are an error now if a function with groups looks at such a result, or if an
  outcome decides about effects in a function without groups. They have always been one for operations in
  functions with groups: a constant like `limit` in `Ok(limit)`, a trait with a method `is_ok` or
  `map` that comes before the one of `Result`, and another macro named `matches!`. Use the path of the
  constant, or another name. The same applies to an operation that returns a reference to a `Result`, if
  the function matches a `&mut` or calls a method such as `is_ok`. Dereference the variable there.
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

## What it costs

Everything happens at compile time. The description is in a branch that never runs, and the optimizer
removes it. Five functions that store results, with contracts for each outcome, have the same
instructions as with flat contracts, and as with the version before results in variables were followed.

### Flat contracts

Contracts without groups pay for outcomes that they do not have. Since outcomes exist, `cargo check` took
up to 17 percent longer for them. Most of that is gone. Milliseconds, with an empty program at about 45:

| `cargo check` | Before outcomes | With outcomes | Now |
|---|---|---|---|
| 40 functions that await each other | 214 | 234 | 220 |
| 40 operations in one function | 121 | 142 | 125 |
| 32 branches in one function | 181 | 208 | 186 |
| 8 nested loops with jumps | 261 | 292 | 276 |
| The same with `on_ok` and `on_err`: 40 functions | – | 273 | 255 |
| 40 operations | – | 151 | 133 |
| 32 branches | – | 235 | 206 |
| 8 nested loops with jumps | – | 298 | 278 |

- **One call for each operation.** `attempt` adds the effects for both outcomes and compares them with the
  budget. The compiler has to find the labels of the operation in the contract only once.
- **One associated type for two states.** `Split::Output` is a pair. The compiler infers the position of
  each label for every projection again, so two of them meant that everything was inferred twice.
- **One state if the outcomes do not differ.** `Dependent` tells that for a grade, and `Attempt` then adds the
  effects once. This is the same code as for grades with outcomes, not a second checker: both use
  `Charge`, `Allows` and `WithinBudget`.

Only functions in which an outcome decides have to be described twice. Median of 15 runs on the same machine
in milliseconds, and the number of tokens that the macro generates for the whole program:

| `cargo check` | Before | Now | Tokens before | Tokens now |
|---|---|---|---|---|
| 40 functions that await each other | 229 | 233 | 28,000 | the same |
| 40 operations in one function | 148 | 148 | 14,085 | the same |
| 32 branches in one function | 185 | 189 | 21,549 | the same |
| 8 nested loops | 102 | 102 | 5,484 | the same |
| 20 stored results that only the log looks at | 91 | 92 | 6,241 | the same |
| One operation after an error | 65 | 66 | 3,870 | 4,031 |
| 20 times `match` with an early return | 95 | 108 | 7,924 | 8,175 |
| 20 stored results, and then an operation for each error | 128 | 185 | 9,081 | 15,611 |

An empty program takes 56, and differences up to 4 are noise. The code is the same in the first five rows,
because the first description is the one from before.

What a grade consists of is always passed on as an associated type. An earlier version used type parameters
that the compiler infers. That led to further messages about types that nobody has written whenever an
operation had no grade.

### Results whose outcome is open

Milliseconds for one function that performs a number of operations, keeps all results, and looks at them
only at the end:

| Results | 1 | 4 | 8 | 20 | 40 |
|---|---|---|---|---|---|
| `async fn`, check | 46 | 47 | 48 | 52 | 61 |
| In the order of the operations | 59 | 70 | 87 | 137 | 232 |
| In reverse | 58 | 68 | 86 | 134 | 228 |
| Each one twice | 61 | 72 | 90 | 151 | 280 |
| With `match` | 57 | 68 | 80 | 117 | 189 |
| With a branch for each one in between | 58 | 73 | 88 | 140 | 245 |
| From nested blocks | 57 | 71 | 87 | 138 | 240 |
| In loops | 63 | 79 | 98 | 163 | 284 |
| Never | 58 | 67 | 73 | 92 | 127 |
| Each one with a label of its own | 58 | 94 | 152 | 405 | 1186 |

The size of the description grows in proportion to the number of results, which a unit test in `flow.rs`
confirms. Each check adds up all pairs that are open, so without further measures it would grow with the
square. `prepare` therefore declares a variable for each partial sum, and later checks use it. That took 40
results from 807 to 232 milliseconds.

The last row is different because the contract itself has 40 entries then. Each of the 40 operations
changes one of them, and the compiler looks at all of them for each `?`. It is still a power and not
exponential: twice as many labels take about three times as long.

Nothing needs a higher recursion limit: 64 open results compile with the default one. The compiler uses
170 MB for 40 results instead of 146 MB without efekt, and 302 MB with 40 labels.

There is no limit on the number of results. If a function is slow to check, move a part of it into another
function: its contract is all that remains of its results.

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
