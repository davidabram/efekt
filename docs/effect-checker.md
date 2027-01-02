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
   operand of each `.await` in `recorded(operation, environment, slot)`, which starts the operation and
   gives the slot the type of its grade. `flow/slots.rs` declares the slots. The result is a small tree of
   `Steps`: operations, exits, jumps, branches, blocks and loops.
2. `flow/iterations.rs` finds out how often a `for` runs its body, and wraps the iterator in
   `counted(iterator, slot)`. `flow/outcomes.rs` finds out whether a value is `Ok` or `Err`, and
   `flow/bindings.rs` which variable holds which result. `flow/steps.rs` defines the tree.
3. `flow/description.rs` describes the tree as calls of functions such as `attempt`, `either` and
   `can_end`. These are in a branch that never runs. `flow/situation.rs` is what is known about stored
   results at a place, and `flow/joins.rs` what is left of it where several ways meet.
4. `grade/flow.rs`, `grade/outcome.rs` and `grade/iteration.rs` in `efekt` give these functions their
   types. A state is a list of effects, each with a least and a greatest number of occurrences.
   `grade/count.rs` does the arithmetic.
5. If the contract depends on the length of a slice, `symbols.rs` finds out which slices there are, and how
   callers see them. `number.rs` parses the numbers. `flow/slices.rs` finds out how long the parts of a slice
   are and what conditions say about them, and `flow/cases.rs` divides the lengths into cases.
   `grade/linear.rs` does the arithmetic, `grade/arguments.rs` replaces the lengths in the contract of a
   function that is called, and `grade/collections.rs` checks what is an array or a `Vec`.
   [More about that](#contracts-that-depend-on-lengths).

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

**A contract must not change what the function does.** If something can only be checked in another form, that
form must never run. [Macros](#macros) show how.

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
| Anywhere in the body, the first result of `repeat` | `least` | `greatest + (n - 1) * b` |
| After all iterations, the second one | `least + n * a` | `greatest + n * b` |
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

A body that only performs operations, one after the other, needs none of this. Each operation then occurs
`n` times as often, and `spend_each` adds that at once. The greatest number only grows, so the state after
the last operation is also the limit for everything before. Such a loop is part of the code around it. If
that is never reached, its effects do not have to be declared.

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
  `let limit @ _ = ();` compiles. That is not necessary for an `if let` without `else` if the contract only
  has upper limits and the body only performs operations: values that do not match have fewer effects then. Names that begin with a capital letter always count as constants, and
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

### Macros

Only the compiler knows what a macro of the user expands to. It could jump, perform an operation, or declare
another `items`. An earlier version evaluated every macro in a closure, which rules out all of that, but is
another program: after `let count = 3; replace!(count);`, the function continued with 3 instead of the value
from the macro, and `field!(state.count) += 1` changed a copy.

**Jumps.** The closure is now only a proof. It returns `Contained`, which nothing else can return, so a hidden
`return`, `?`, `break`, `continue` or `.await` does not compile.

- A macro that is a **statement** remains where it is. The closure contains a copy in front of it, in a branch
  that never runs.
- A macro that is an **expression** cannot have such a copy, because only its surroundings tell its type. So it
  is in the closure, and the body with the description never runs. `Flow::plain` is a second body without any
  of that, and the same as in a function without a contract. The first one is then in a future that is never
  created. Otherwise it would take part in the size of the future.

**Names.** What is known about a variable from before a macro is only used if the compiler confirms that the name
still means this variable:

```rust,ignore
let count = items.len();
let guard: DeclaredBeforeMacro<'_>;
replace!(count);
if false {
    guard = same_variable(&count); // borrows `count` for as long as `guard` exists
    return never();
}
for index in 0..count { /* … */ }
```

The `return` drops all variables in the opposite order of their declaration. If the macro has declared `count`,
then it is dropped before `guard`, which still borrows it. That is an error. If it is the variable from before,
nothing happens. Names and the origin of their tokens do not matter here, so this is true for procedural macros
as well. `same_function` does the same for the name of a function that is called with lengths, because a closure
such as `|a, b| copy(b, a)` could have replaced it. The borrow could make the future larger, so this body does
not run either.

This does not cover constants and statics, which are never dropped, and which exist in the whole block. So at the
beginning of a block with a macro as a statement, `let items @ _ = ();` in a `const` proves that no item has the
name of a variable about which something is known.

A macro with the name of one from the standard library needs none of that if its copy is in parentheses. The
compiler accepts only an expression there, and that declares nothing. The name decides which proof is used, and
never whether there is one.

`tests/transparency.rs` runs functions with and without a contract, and compares what they read and drop, in which
order, and what they return. It covers macros in both positions, shadowed names, places, values that are moved
only sometimes, temporaries and early returns. Everything else that `#[effects]` adds to a body that runs is a call
which returns its argument, or a variable without a size. The exception is `panic!` and the other macros that never
complete. They are still evaluated in a closure, whose type proves that nothing follows.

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
outcomes apart from the names of variables. The ranges are types, so nothing here calculates numbers in the
macro. Numbers such as `items.len()` are part of ranges like any other.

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
  functions with groups: a constant like `limit` in `Ok(limit)`, with the exception above, a trait with a method `is_ok` or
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

## Contracts that depend on lengths

```rust,ignore
#[effects(Read = exactly(items.len() * 2 + 1))]
async fn process(items: &[Item], users: &[User]) -> Result<(), Error>
```

> For all lengths of all slices, every execution satisfies the contract with these lengths.

Each slice has a length that is one natural number as long as the function runs, because nobody can change a
`&[T]` or the variable that holds it. Nothing else is known about these numbers, except for what the function
[finds out](#cases-of-the-lengths).

### Numbers

| In the contract | Type |
|---|---|
| `1` | `Times<1>`, as before |
| `items.len() * 2 + 1` | `Linear<Times<1>, Each<items_len, Times<2>, Each<users_len, Times<0>>>>` |
| `items.len().min(5)` | `Linear<Times<0>, Each<items_len, First<Times<5>, Times<1>, Times<0>>, …>>` |
| `items.len().saturating_sub(5)` | `Linear<Times<0>, Each<items_len, First<Times<5>, Times<0>, Times<1>>, …>>` |

`Linear<C, T, D>` is `C + T - D`. `T` lists **all** slices of the function in the order of its parameters, so
equal numbers have equal types, and two numbers can be added and compared part by part. The macro turns an
expression into this form, and rejects everything that has none. Digits are added and multiplied as always,
so the work depends on the number of digits, and nothing overflows. Literals that do not fit into `u64` are
errors of the macro.

- `C + k1 * n1 + k2 * n2 <= C' + k1' * n1 + k2' * n2` holds for all lengths exactly if `C <= C'`, `k1 <= k1'` and
  `k2 <= k2'`. The comparison therefore accepts everything that is true, and needs no solver. Anything else is
  `Unordered`, which fulfills no bound.
- If two ways meet whose numbers are not comparable, the state contains the greater one of each part as the
  upper limit, and the smaller one as the lower limit. `max(n, 1)` becomes `n + 1`. That is always safe.

### Limits of lengths

`items.len()` counts once for each element. In `items.len().min(5)`, the first 5 elements count once and the others
not at all. So the factor of a length is either a number, or a list that says what the elements count, in order:
`First<N, K, R>` is `K` for each of the first `N`, and `R` for those after them.

> The value for `n` elements is the sum of what the first `n` of them count.

Everything else follows from that, element by element:

| Operation | What each element counts |
|---|---|
| `a + b` | The sum. `n.min(5) + n.saturating_sub(5)` counts 1 everywhere, and that is `n` |
| `a * 3` | Three times as much |
| `n.saturating_sub(10).min(20)` | 0 for the first 10, 1 for the next 20, then 0 |
| `a.min(k)` and `a.saturating_sub(k)` | The same as before up to the element with which the sum reaches `k`, or from there on. That one can be divided between both |

**One way to write each number.** No piece is empty, and two pieces next to each other are different. `Piece` and
`Continue` make sure of that whenever a list is made. So equal numbers have equal types, as before.

**Comparison.** `C + a(n) <= C' + b(n)` holds for all `n` exactly if `C - C'` is at most the least value of
`b(n) - a(n)`. This difference only turns where a piece of `a` or `b` ends, so one pass over both lists finds its
greatest and least value, without any `n`. With several slices, each of them can have the length for which its own
difference is the greatest, because nothing relates their lengths. So the sum of these values decides, and the
comparison is still complete: it accepts exactly what is true for all lengths. If a difference grows without an end,
the numbers are `Unordered`.

**What has no list.** A contract can only contain numbers that are at least 0, and that do not become less for
more elements. That is why `5 - items.len()` is an error, and why the constant part stays outside of the list.
For `(a.len() + b.len()).min(5)`, there is no such list for each slice. The macro rejects it instead of using a
greater number. Nor is there one for `(items.len() * 2).min(LIMIT)`: a single element can be the one that reaches the
limit, and only the macro can divide it, if it knows the number.

**Products.** In a loop over `a` with a loop over `b.iter().take(5)` in it, the greatest number is `a.len() * 5`. It is
linear because the list of `b` has an end: its sum is at most 5. The product is only without a limit if neither
factor has one.

Other ways would be:

- **More cases.** A `min` in the contract could be one more [cut](#cases-of-the-lengths), and each case would be linear
  again. But a caller has to divide its lengths in the same way, for each limit of each function that it calls, and
  there are at most 12 cases. Constants would not work at all, because the macro does not know where to cut.
- **Names for windows**, as in `Window<items_len, 10, 20>`, which count like another slice. Then
  `min(n, 5) + saturating_sub(n, 5)` and `n` are different types, and the comparison needs a rule for each pair of them.
- **Tests with constants**, as in `const { assert!(…) }`. Generic functions are only evaluated when they are compiled
  to machine code. `cargo check` would accept wrong contracts, and there would be no message about the effect.

### Values of constants

The macro sees `PAGE_SIZE`, and only the compiler knows the value. A type cannot calculate with a `const` parameter on
stable Rust. So the macro lets the compiler calculate one digit after the other:

```rust,ignore
Digits<{ declared(PAGE_SIZE, 0) }, { declared(PAGE_SIZE, 1) }, …, { declared(PAGE_SIZE, 9) }>
```

`declared` is a `const fn` that returns a digit, and `Digits` removes the leading zeros. The result is the same type as
for the literal. This has some consequences:

- **No registry, and no guess.** The name is resolved by the compiler where it is written. Imports, other names,
  modules, other crates and associated constants work without a rule for them. The signature of a function contains the
  value, so callers need no access to the constant.
- **The target decides.** A constant such as `usize::MAX >> 24` has the value for the target, as in the loop itself.
  All calculations with digits are exact, whatever the width of `usize` is.
- **10 digits.** One more is an error in a contract. In an iterator, nothing is known about the number then, so only
  limits before it count. A literal is part of the syntax and can have every value of `u64`.
- **The place matters.** Within the block of the function, `PAGE_SIZE` could be something else. The types for the
  contract are therefore declared outside of this block. Those for `take(PAGE_SIZE)` are at the loop, where the
  name means what it means for the call itself.

Each name is evaluated up to three times for each function: in the signature, in the description, and in the
loop. That is most of what a constant costs, see [below](#what-it-costs-to-count-lengths).

**Which names are followed.** The macro cannot see whether `SIZE` is a parameter of the `impl` around the function.
Stable Rust allows no calculation with those, so `decimal(SIZE, 0)` would be an error in a program that had
compiled before. There are three rules for iterators:

1. Names with a single letter are never followed, and neither are `Self::…` and everything in `unsafe` code.
2. If the contract contains `unlimited` and no constant, no name is followed. Such a function can only need the
   value for another label. Then the contract has to name a constant, or the loop needs a literal.
3. All other names are. A parameter with a longer name is an error of the compiler, which can be avoided with
   `let size = SIZE;`.

### Loops over slices

A loop runs `n` times, and `n` can be 0. In the table [above](#loops), the upper limit in the body is
`greatest + (n - 1) * b`. That is what `D` is for: `greatest + n * b - b`. The body only runs if `n` is at
least 1, so this is never negative. After the loop, there is no `D`.

- A `break`, `?` or `return` can happen in any iteration. So its lower limit is the one before the loop, and
  its upper limit that of the body.
- A constant number of iterations multiplies a `Linear`. If the number of iterations is a length and so is what
  happens in each of them, the product is only a `Linear` if one of them [has a limit](#limits-of-lengths). Otherwise,
  the upper limit is `WithoutLimit`. The lower one only contains the constant part of an iteration.
- `for id in ids { read(id).await; break; }` performs at most 1, and this is at most `ids.len()` only because
  the body does not run for an empty slice. So such a loop has a case for that, see below.

### Cases of the lengths

Is one read allowed by `at_most(items.len())`? Only if there is an item. What the function finds out about
that could be a fact that the checker carries along every path, and merges where paths meet. But the length of
a parameter never changes. So `items.is_empty()` is a property of the arguments, and not of a place in the
function, and there is a simpler way:

1. `cases::cuts` collects every number of elements from which on the function behaves differently. The cut of
   `items.is_empty()` is 1, that of `items.len() > 3` is 4, and that of `&items[2..]` is 2.
2. `Case::all` divides all lengths at the cuts. With the cuts 1 and 4, the cases are 0, 1, 2, 3, and at least 4.
3. The body is described once for each case. Every condition about a length has a known result in it, so the
   checker leaves out the branch that is impossible.

The types for the lengths belong to a case: for the last one, `items.len()` is `4 + n`, where
`items_len_minus_4` stands for `n`, which can be any number again. This has some consequences:

- **Nothing can be forgotten or kept for too long.** A fact that is true in one branch has no influence after
  it, because the case is the same everywhere. All ways through the function are described in every case, and
  the contract has to hold in each of them.
- **No conditions in numbers.** `1 <= items.len()` becomes `1 <= 1 + n`, and the
  [comparison](#numbers) from before accepts it. The arithmetic and the states are the same as without cases.
- **No subtraction.** The length of `&items[1..]` is `n` in the case `1 + n`. `k - 1` only exists where `k` is
  at least 1. In the case 0, `&items[1..]` panics. `Kind::Require` describes this: the function does not go on
  from there. What it has done before still counts, and so does the contract up to this place.
- **Separate slices stay separate.** With two slices, the cases are all pairs. `left.len() == right.len()` cuts
  nothing, so both results are possible in every case.

A function without such a condition has one case, which is the description as it was before.

**What decides about a length.** `Comparison` finds `is_empty` and comparisons with a literal, `Access` the
methods that return an `Option` or panic, and `Bounds` the limits of a part. Patterns for `Some` and `None`
are those of [`Ok` and `Err`](#which-outcomes-are-known), with the same rules for constants and guards.
[Patterns for the slice](#patterns-for-slices-and-lengths) and [adapters](#iterators-with-adapters) have sections
of their own. For a loop over a slice, `Departures` finds out whether there is an operation after which the loop
never continues. Only then is there a difference between no iteration and one: everything else occurs for each
element anyway.

**Every length has a case.** `Interval::between` begins at 0, each interval begins where the one before it ends,
and the last one has no end. So every length is in exactly one interval, whatever the cuts are, and all
combinations of the intervals contain all combinations of the lengths. A missing or unnecessary cut can only
make a condition unknown, or lead to a case more. No case is left out because it looks impossible.

**How many cases there are.** At most `CASES`, which is 12, for all slices together. If there are at most
`WIDTH` lengths between two cuts, which is 4, each of them is a case of its own. In wider gaps, such as 0 to 19
in `if items.len() < 20 { … }`, one case is for all of them. Its length is `n.min(19)`, so the numbers only have to be
right for lengths up to 19. The case from 20 on has no such limit.
If there are still too many cases, the slices with the most of them are not divided. For these:

- A comparison can have both results, so both branches count.
- A part such as `&items[2..]` has an unknown length. A loop over it has no upper limit, and a lower limit of 0.
  The number of iterations with `skip` and `take` is still exact, because it needs no cases.
- An access such as `&items[2..]` might panic or not. What comes before it has to fit into the contract for an
  empty slice as well, and what comes after it counts.

So a contract can be rejected only because there are too many cases, but never accepted. The number of cases does
not depend on how many ways there are through the function.

**Parts.** `Size` is the length of a parameter without a number of elements, or a literal. So `&items[2..][1..]`
is `items.len() - 3`, and `&items[..3]` is 3. A variable for a part has a companion like one for the slice
itself. In a pattern such as `Some((head, tail))`, it is declared at the beginning of the branch. So the names
belong to this condition and this branch. An `if` within the condition has names of its own, which end with its
branch.

### Facts in variables

A variable without `mut` never changes, so it is enough to know what its value says about the lengths. There is no
other state, and no place where anything has to be merged. `bindings::Fact` is one of these:

| Fact | For | What it contains |
|---|---|---|
| `List` | `let tail = &items[1..];` | The `Size`, and how the type has to look |
| `Length` | `let count = items.len();` | The same `Size` |
| `Predicate` | `let is_empty = count == 0;` | The number of a `Condition` in a table of the function |

`Bindings` finds the innermost name with the rules for [results](#which-variable), and each fact has a companion
variable `__efekt_length_<name>`. Its type is `Length<U>` for a list or a length, and `Length<Fact<7>>` for the
predicate 7. Every use contains `known(count, __efekt_length_count, claim)` in place of `count`. So as before, the
compiler confirms what the macro believes about a name. Two predicates never have the same type.

- **A fact begins with its value.** `self.fact` only accepts a few expressions: a name, `len()`, parts, and the
  conditions of the [cases](#cases-of-the-lengths). Parentheses and a written type `usize` or `bool` make no
  difference. Everything else has no fact: a calculation, a cast, `min`, a function or a block. There is no
  arithmetic, and therefore no question of what happens if it overflows.
- **A fact ends with the name.** A `let` with the same name hides it, also in an inner block, and it is back after the
  block. If a variable *without* a fact hides one with a fact, the old companion is still visible. Another variable
  with this name could then find the wrong companion, so it gets no fact (`is_outdated`).
- **Variables that can change have none.** That means `mut`, `ref`, a `let` without a value, `#[cfg]`, and patterns
  other than a single name.

**A stored condition is not evaluated again.** `let go = !ids.is_empty() && read(id).await.is_ok();` is described
where it is, with its short circuit. The fact that remains is `Condition::about_lengths`: the same condition, in which
everything that is not about a length is `unknown`. `go` is then `1 <= n && unknown`, which has no steps and no
operations. So a use of `go` never counts an effect again. `unknown` stands for both answers, and two uses of `go`
can have different ones. That adds ways that do not exist, but removes none.

### Patterns for slices and lengths

`patterns::Lengths` is a set of lengths, as intervals. `Subject::matched` returns two sets for each pattern:

| Pattern | `possible` | `certain` |
|---|---|---|
| `[]` | 0 | 0 |
| `[first, .., last]` | 2 and more | 2 and more |
| `[0, rest @ ..]` | 1 and more | none |
| `1 \| 3..=5` | 1, 3, 4, 5 | the same |
| `[first, ..] if first.is_new()` | 1 and more | none |
| `LIMIT`, and everything unknown | all | none |

A value whose length is not `possible` does not match. One whose length is `certain` does, whatever the elements
are. In between, both can happen. So the condition of an arm is `certain || (possible && unknown)`. A `match` is the
same as `if` and `else if` with these conditions, in the order of the arms. What one arm takes for certain is
impossible in those after it, and nothing else is. That a guard or an element has failed is not used for anything.
After the last arm, the function does not go on, because the compiler has checked that the arms are complete.

- **Names can be constants.** In `[first, ..]`, `first` is a variable or a constant. If a set relies on a variable,
  `prove_names` adds `let first @ _ = ();` to the generated code, which is an error for a constant.
- **Literals have to fit.** `70_000..` is not that number where `usize` has 16 bits, if a crate allows
  `overflowing_literals`. So greater literals than `u16::MAX` are compared with `usize::MAX` at compile time, on the
  target and not where the macro runs. This concerns every literal in a comparison, a pattern, a part or an adapter,
  even if it is no limit of the resulting lengths: `0..=5_000_000_000 | 100..` is every length, unless the first
  literal is 705,032,704. The largest literal of a chain such as `skip(a).skip(b)` is enough, because the macro adds
  them with 64 bits. A sum that no length reaches only leads to a case that never occurs.
- **Macros can be `..`.** `[first, rest!()]` has two elements or any number of them, which only the compiler knows. So
  such a pattern can match one element less or any number more, unless it contains another `..`.
- **Names for the rest.** `rest @ ..` in `[_, rest @ .., _]` is the part `1..n - 1`, with a fact like any other part.
  Names of single elements hide other facts.
- **Left out.** A `match` with a `#[cfg]` on one of its arms, and arrays and vectors themselves, for which the patterns
  have another meaning. `items.as_slice()` of a vector is a slice.

### Iterators with adapters

In `for id in items.iter().skip(10).take(20)`, a `Window` describes the elements that the loop visits: those from the
position `a` on, and at most `b` of them. It follows the methods in the order in which the iterator applies them:

| Method | `a` | `b` |
|---|---|---|
| None | 0 | no limit |
| `take(k)` | stays | `min(b, k)` |
| `skip(k)` | `a + k` | `b - k`, or 0 |
| `enumerate()`, `rev()` | stays | stays |
| `filter(…)`, `filter_map(…)` | stays | stays, but the loop can visit fewer |

`rev` changes which elements these are, but not their number. For a slice with `n` elements, the number is
`n.saturating_sub(a).min(b)`, which is one of the [limited lengths](#limits-of-lengths). If both numbers are literals,
the lengths are also cut at `a` and `a + b`. That makes the numbers in the messages shorter: 0, then `n - a`, then
`b`. If the loop can end after an operation, `a + 1` is a cut as well. A large literal is one cut more, and not a
million cases.

**Constants.** The macro cannot calculate `a` and `b` if one of them is a [constant](#values-of-constants). It writes
the methods as a list of types instead, such as `(Skipping<OFFSET>, (Taking<PAGE_SIZE>, ()))`, and `Adapt` calculates
the number. This is the same table as above, with types. There are no cuts at the constants. So if a loop over
`items.iter().skip(OFFSET)` always ends after its first operation, nobody knows that there is an element after the
first `OFFSET`. The contract `at_most(items.len().saturating_sub(OFFSET))` is then rejected, and `at_most(1)` is not.
A loop that only ends after some of the operations has no such problem, and neither has one with `take(PAGE_SIZE)`.

**How the methods are checked.** The macro sees the name `take`, which could belong to anything. It never replaces a
call, because `Iterator::take(iterator, 10)` would be another program if `take` is another method. Instead, it adds
closures next to the call, which never run:

```rust,ignore
for id in adapted(
    known(items, __efekt_length_items, claim).iter(),
    |iterator| { use ::core::iter::Iterator as _; iterator.skip(0).take(0) },
    |iterator| { use ::efekt::__private::Fallback as _; iterator.skip(0).take(0) },
).skip(10).take(20)
```

1. **No own methods.** `adapted` requires that the iterator at the beginning is `Standard`, a list of types of the
   standard library without such methods. Each adapter is one as well.
2. **No other trait by value.** If a trait in scope has a `take(self, …)` for this iterator, it is as good as the one
   of `Iterator`, which the first closure brings into scope. The compiler then reports that there are two.
3. **No other trait by reference.** A `take(&self, …)` only wins if `Iterator` is not in scope, for example with
   `#![no_implicit_prelude]`. `Fallback` has such methods for every `Standard` iterator. They return something that is
   no adapter, and lose against `Iterator`. If that is not in scope in the second closure, the compiler finds those of
   `Fallback`, or reports that there are two.

Both closures take the iterator itself. A value of another type would prove nothing: a trait can have the right
methods for that type, and another trait the wrong ones for the iterator. The literals are not in the closures, but the
macro leaves those in the call as they are. The second point depends on a rule of Rust. If the methods of a trait hid
those of its supertraits one day, `trait Mine: Iterator` could have its own `take`. The test
`graded_adapter_names.rs` contains such a trait, so a new compiler with that rule would be noticed.

If the length of a slice decides, a chain that cannot be confirmed is an error. For every other iterator, `limited`
selects between two methods with the same name: one for `Standard`, which returns the limit `k` of `take(k)`, and one
for everything else, which returns `Unknown`. So an own iterator with an own `take` compiles, and has no limit.

`size_hint` and `ExactSizeIterator` are safe traits that can say anything. Nothing here uses them. Neither
does the closure of a `filter` matter: the lower limit is 0.

### Which slice

The macro sees only names. `items` could be the parameter, an inner variable, a constant, or something from
a macro. Two things have to agree before a loop or an argument counts as a slice:

1. **`Bindings` finds the parameter** as the innermost name, by the rules for
   [results in variables](#which-variable).
2. **The compiler finds the companion.** Next to each slice is a variable `__efekt_length_items` of the type
   `Length<U>`, whose name has the origin of the name of the slice. The generated code uses it with the origin
   of the name at that place. `U` is the length as a list like `T` above.

`let other = items;` creates another companion with the same type, unless `other` is `mut`, has a type that is
not `&[T]`, or a `#[cfg]` could remove the statement. The same goes for [parts](#cases-of-the-lengths).
Everything else has no companion, such as the values of blocks and functions.

Wherever a condition, a position or a part relies on the length of a slice, the generated code contains
`known(items, __efekt_length_items, claim)` in place of `items`. It returns `items`, and only compiles if the
companion has the type of the claim. A macro that declares another `items` does not declare another companion, so
[the compiler confirms](#macros) that the name still means the same variable.

Hygiene keeps macros from declaring a companion, but not the user, whose names have the same origin. With
`let __efekt_length_others = __efekt_length_items;`, a loop over `others` would count as one over `items`. So a
graded function cannot contain a name that begins with `__efekt_`, not even as a raw identifier or in the
arguments of a macro.

`iterated(iterator, companion, slot)` accepts only `&[T]`, `slice::Iter<T>` and `Range<usize>`. The iterator is
`items`, `items.iter()` or `0..items.len()`, where `items` has a type that is written as `&[T]`. The own methods
of slices come before those of any trait, so nobody can define another `len` or `iter` for them. Ranges such
as `0..=items.len()` are left out.

The type of a length is an empty `enum` in the generated function. Two functions never share one, even if
their parameters have the same name. It is called `items_len` only because of the messages.

### Arrays and vectors

The length of `[T; N]` and `Vec<T>` is as certain as that of a slice, if the parameter is neither `mut` nor a
`&mut`. But two things are different:

- **Anything can be called `Vec`.** So a contract about `ids: &Vec<u64>` leads to
  `is_collection::<&Vec<u64>>()`, and only the types of the standard library are a `Collection`.
- **Methods of traits can come first.** A slice has its own methods, but `ids.len()` for an array is the one of
  a trait in scope, if there is one for `[T; N]`. Therefore, the trait `SliceMethods` is in scope where such a
  method decides about a length. It has the same names, so together with another trait the call is ambiguous.
  The compiler looks at `Vec<T>`, `&Vec<T>` and `&mut Vec<T>` before it gets to the slice, and there is one
  check for each of them. This depends on what the method is called on: `(&ids).first()` needs the checks for a
  reference, and `let (list) = ids;` those for `ids`. Only a variable with the type `&[T]` needs none.

The length of an array is a symbol like the others. That it is the number `N` is not used, so
`at_most(ids.len())` and `at_most(3)` are different contracts for `ids: [u64; 3]`. Within a function whose
contract depends on no length, an array is what it was before. An argument `&ids` for a parameter `&[T]` has the
length of `ids`. Maps, sets and `VecDeque` are left out.

### What callers know

Names of parameters mean nothing to callers, and closures or function pointers do not even have them. So
the signature contains positions:

```rust,ignore
Grade = Depends<
    (&'a [Item], &'b [User]),
    (Occurs<Read, Exactly<Linear<Times<1>, Each<Argument<0>, Times<2>>>>>, ()),
>
```

For `process(all, users).await`, the macro generates this:

```rust,ignore
let mut callee;
called({ callee = process; callee }(all, users), environment, callee, (L0, (L1, ())), slot).await
```

Both mentions of `callee` have the same type. So the parameters that are compared are those of the function
that is called, with the same generic arguments. `L0` is the companion of `all`, or `Unmeasured` if there is
none. `Apply` checks the parameters, and returns `Applied<L, G>`: the contract `G` for the lengths `L`. Only
the description evaluates it. `Measure` replaces each `Argument<I>` by the list in `LI`, multiplied by its
factor, and adds everything. With `Unmeasured`, the number is anything from 0
to `WithoutLimit`. This only uses the type of the function, so it makes no difference in which crate it is,
or under which name.

**A call is not always the call of the function with the contract.** `second(users, read_all(orders))` returns
an effect whose contract is about `orders`, and `users` is at position 0. The types of both slices can be the
same, so types alone never tell which one is meant. Three things rule that out:

- `Depends` contains the types of all parameters, and `called` requires that `process` has exactly those. A
  function that receives the effect would have a parameter whose type contains itself.
- A closure such as `|a, b| copy(b, a)` has the right types. So the macro uses `called` only if the function is
  the name of an item: a path with several segments, or a name that no pattern in the function introduces.
- An item can have `Depends` in its signature as well, and return `copy(b, a)`. The types are right then, and the
  grade is that of `copy`. But it is about the parameters of `copy`, and not about those of the item. So
  `called` also requires `Checked`, which only the effect that `#[effect]` creates implements. A type
  `impl Computation` has no other traits than those in the signature, and only the macro writes this one.

If one of them is missing, the call is an error. Nothing falls back to the types.

The types of the parameters are in the return type, so their lifetimes need names. The macro adds `'__efekt_0`
and so on, also for a return type that borrows from the only one of them. That is why `impl Trait` is not
possible for parameters here. Existing signatures do not change, because only contracts with a length are
affected.

Everything else that receives a `Depends` treats all lengths as unknown: combinators, `provide_to`,
`check_grade`, and functions whose own contract contains no length.

### What it costs to count lengths

The numbers are [below](#what-a-contract-costs). A large factor takes longer because of its digits, and not
because of its value. The futures have the same size with and without the cases, which only exist for the
compiler. The contracts of 200 functions add this many million instructions to `cargo check`:

| Function | Cases | Instructions |
|---|---|---|
| A loop over a slice, `exactly(ids.len())` | 1 | 2,310 |
| `if !ids.is_empty()` with one operation | 2 | 2,782 |
| A loop that ends after an operation | 2 | 4,194 |
| `split_first`, an operation, and a loop over the others | 2 | 5,662 |
| A length and a condition in variables, with one operation | 2 | 3,656 |
| `match` with `[]` and `[head, tail @ ..]`, an operation, and a loop over the others | 2 | 5,560 |
| `ids.iter().take(10)` and `at_most(10)` | 1 | 3,552 |
| Two loops with `take(10)` and `skip(10)`, `exactly(ids.len())` | 2 | 6,150 |

Limits of lengths came later. The same programs then took 3 percent longer to check in total. Two loops with `take(10)`
and `skip(10)` took 10 percent longer, because both cases calculate with a limit. These are the milliseconds that
`cargo check` needs for 200 functions, without and with the contracts:

| Function | Without | With |
|---|---|---|
| `exactly(ids.len())` | 517 | 997 |
| `exactly(ids.len().min(10))` | 574 | 1,615 |
| `exactly(ids.len().min(1_000_000))` | 557 | 2,026 |
| `exactly(ids.len().saturating_sub(10).min(20))` | 582 | 1,877 |
| The same with two constants | 569 | 2,962 |
| Two pages that another crate loads | 641 | 2,918 |

For contracts that need no cases, the number is the same as before within 2 percent. Functions that use no variables,
patterns or adapters for their lengths pay less than 0.3 percent for them. A function that already stored a condition
takes 14 percent more than when nobody knew what the variable means. That is about 1.5 million instructions for each
variable, for its companion and the proof of its name. It makes no difference whether the variable is used later.

### What is not known about lengths

These could be supported, and count as unknown today:

- Calculations such as `items.len() - 1` and `count / 2`, and casts. Integers can overflow, and division is not linear.
- Variables with `mut`, and results that depend on a loop.
- The guards of a `match`. They can be evaluated more than once, and the next arm can be the one that runs. A name
  from a pattern also says nothing within its own guard, or within the rest of a condition with `&&`.
- Constants in place of literals in conditions and parts: `&items[..LIMIT]` and `items.len() > LIMIT`. The macro needs
  the number to find the cases. In `take(LIMIT)` and `skip(LIMIT)`, they are known.
- `take` and `skip` with a variable. The loop could still have the limit of the iterator before it.
- `items.first().is_some()` and `matches!(items.first(), Some(_))`.
- `a & b`, `a | b` and `match is_empty { true => …, false => … }` for conditions.
- `(&items).first()`, if `items` is a slice already. It is supported for arrays and vectors.
- Patterns for an array or a vector itself.
- Iterators in variables, and all other methods: `map`, `chain`, `zip`, `step_by`, `chunks` and `by_ref`.
- `exactly(items.len() - 1)` in a contract, which has no meaning for an empty slice. Use `saturating_sub`.
- `a.len().min(b.len())` and `(a.len() + b.len()).min(10)`. The first one is what `zip` would need.
- `min` and `saturating_sub` with a constant after a length that counts more than once, as in
  `(items.len() * 2).min(LIMIT)`. With a literal, the macro can divide the element that reaches the limit.
- Parameters such as `const SIZE: usize` in contracts. The compiler cannot calculate with them on stable Rust.
- Two lengths that depend on each other, as in `left.len() <= right.len()`. This is what the cases are not made
  for, because there would have to be a symbol that both of them share.

### What Verus could prove

None of this exists. These are obligations that the types cannot express, and that the checker rejects or
counts as unknown today:

| Obligation | Example |
|---|---|
| Nonlinear numbers | `for user in users { for order in orders { … } }` performs `users.len() * orders.len()` |
| Loops that depend on data | `while let Some(page) = next(page).await` ends after `pages` iterations |
| Loop invariants | `total` is the number of effects so far, and never more than a variable of the function |
| Relations between lengths | `left.len() == right.len()`, or `middle <= ids.len()` for a variable |
| Numbers with other functions | At most `max(ids.len(), 1)` or `ids.len() / 2`, which a contract cannot express |

Such a proof would be about a model of the function, and not about the code that runs. It would need a way
back into a contract that is as visible as `assume_grade`. Nothing in the checker is prepared for it.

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

### What the borrow checker has to see

The description is in `if false { let _ = impossible(); ... }`. That function returns a type without values,
so no path leads past the call. The compiler checks the types there, but not the borrows, which saves much of
the time. Code after a `return` would be as cheap at first. But the compiler does not keep the results for
functions that contain such code, and would check all of them again after each edit.

The types are enough for everything except one thing: `Lent<'a>` and `Lent<'b>` are two labels, and only the
borrow checker can tell them apart.

So three things are where the borrow checker sees them. The comments tell what each of them compares:

```rust,ignore
graded(move |environment, contract| async move {             // the signature, and `contract`
    let (slot0, (slot1, ())) = link::<Contract, _>(contract); // `contract`, and each slot
    let first = recorded(load(first), &environment, slot0).await?; // a slot, and its operation
    // ...
})
```

`link` requires `G: DeclaredIn<Contract, I>` for each slot, where `G` is the grade of the operation and `I` lists
the positions of its labels in the contract. The description infers the same `I`, because `Charge` finds each
label at its position in the state. So the numbers are counted for exactly those labels that the borrow
checker has compared. The description uses nothing but these positions, so it can stay in the
branch that the borrow checker skips.

Two positions are special:

- `Nowhere` is for an operation that is never performed, which can have any label. `Charge` has it only for
  the state `Unreachable`. If the description mentions an operation several times, each mention has its own
  position, because one of them can be unreachable and another one not.
- `Undeclared` is for a label that the contract does not have. `DeclaredIn` accepts it, and no state does. The
  only purpose is that the message names the label.

### Which lifetime a label has

Labels are equal if they are the same type, including all lifetimes. It does not matter whether a contract
names them. This one is correct:

```rust,ignore
#[effect]
#[effects(Lent<'_> = exactly(1))]
async fn lends(book: &u64) -> Result<u64, String> {
    lend(book).await
}
```

And this one is an error, because callers would read that the function has lent `book`:

```rust,ignore
#[effect]
#[effects(Lent<'_> = exactly(1))]
async fn lends_another_book(book: &u64) -> Result<u64, String> {
    let other = 1;
    lend(&other).await // error: `other` does not live long enough
}
```

**A contract is written twice, and only the signature gives it a meaning.** The macro needs the contract in the
return type and in the body. The same words can mean something else there. In a return type, `'_` is the
lifetime of the only parameter that has one. In a body, it is any lifetime that fits. The same is true for
everything that leaves out a lifetime without showing it: `Lent` instead of `Lent<'_>`, `&str`, an alias or a
macro that contains one of them, and `Box<dyn Page>`, which means `dyn Page + 'static` in a signature.

Therefore the contract in the body is never used on its own. `graded` passes a value to the body whose type is
the grade in the signature, and `link` requires that the contract in the body is the type of this value. This
does not depend on how somebody has written a lifetime. So the macro does not have to recognize the forms, and
none of them is forbidden. If a signature is not clear, for example `'_` with two parameters that have
lifetimes, the compiler asks for a name as in every other signature.

**Labels do not become longer or shorter.** The compiler can use a `Page<'static>` as a `Page<'a>` if `Page`
contains just a reference. An effect on one is still not an effect on the other, and `check_grade` has never
accepted that. So `Slot` and `Operation` are invariant in the grade: they contain it as a parameter and as a
result of a function pointer. Without that, a label could change on the way from the operation to the
contract. The reference itself can become shorter before the call, as always. `lend(&BOOK)` with a `static`
lends the book for as long as the contract says.

**A contract about slices has other types in the body.** The types that stand for the lengths are declared
there, while the signature contains `Argument<0>`. So `restated` takes the place of the first `link`. It
requires the same labels in the same order, and ignores the numbers, which the macro has written. It also
finds out if one of the types for the lengths hides a label with the same name.

The compile-fail tests `graded_elided_lifetimes.rs`, `graded_lifetime_variance.rs` and `graded_lifetimes.rs`
contain contracts that are wrong in each of these ways, and `graded_lifetime_forms.rs` contains correct ones.
They are examples, and not a proof.

What is left:

- A contract cannot contain two labels that differ only in their lifetimes. The trait solver finds the
  position of a label before the borrow checker knows its lifetimes, so it asks for type annotations. Use two
  different types.
- The messages about lifetimes come from the borrow checker. It names the operation if a value does not live
  long enough. Otherwise it points at `#[effect]` and the parameters, and not at the label.
- `#[emits(Lent<'_>)]` and `assume_grade` are [trusted](#what-is-trusted), and so are their lifetimes.

## What it costs

Everything happens at compile time. The description is in a branch that never runs, and the compiler drops
it. Five functions that store results, with contracts for each outcome, have the same instructions as with
flat contracts, and as with the version before results in variables were followed.

### What a contract costs

`cargo check` for programs of 200 functions, in milliseconds. "Before" is the version that described every
function in code that the borrow checker saw, too. Each row is the sum of two or three programs, and the last
column is about the time that the contracts add:

| | Without contracts | Before | Now | Saved |
|---|---|---|---|---|
| Constant numbers | 1,298 | 3,035 | 2,136 | 50 % |
| Lengths of slices | 1,598 | 4,866 | 3,119 | 52 % |
| Functions that call each other | 1,929 | 4,195 | 3,279 | 39 % |
| Branches, and loops with an exit | 1,356 | 3,183 | 2,406 | 42 % |
| Contracts for each outcome | 1,091 | 2,567 | 2,034 | 35 % |
| Calls of another crate | 1,009 | 2,983 | 2,351 | 31 % |
| A factor of 1,000,000 | 935 | 4,595 | 1,947 | 72 % |
| All of them | 9,216 | 25,424 | 17,272 | 49 % |

These are the lower medians of two runs, and runs differ by a few percent. The compiler executes 53 percent
fewer instructions for the contracts, which does not depend on what else the computer does. After an edit of a
single function, the contracts add 52 percent less time than before.

What remains is mostly the type checker. Every operation is a generic call whose labels have to be found in
the contract, and a call of a function with slices also compares the types of all parameters. A loop with an
exit is described as a whole, and its function is checked again after each edit.

### Flat contracts

Contracts without groups pay for outcomes that they do not have. Since outcomes exist, `cargo check` took
up to 17 percent longer for them. Most of that is gone. Milliseconds, with an empty program at about 45, and
measured before the changes above:

| `cargo check` | Before outcomes | With outcomes | Afterwards |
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
- **One associated type for two states.** `Divide::Output` is a pair. The compiler infers the position of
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

Nothing else that the documentation of `efekt` mentions can make a contract wrong. This is how all parts
relate to that:

| Part | Kind | Why |
|---|---|---|
| `#[effects]` | Checked | The compiler follows every path. What it does not understand is an error |
| `check_grade` | Checked | The grade of the effect has to respect the contract. `Depends` is not accepted as a contract |
| Calls with slices | Checked | See [What callers know](#what-callers-know) |
| Conditions about lengths, parts of slices | Checked | See [Which slice](#which-slice), and [Arrays and vectors](#arrays-and-vectors) for the methods. That the standard library does what it says is taken for granted |
| Lengths and conditions in variables, patterns | Checked | See [Facts in variables](#facts-in-variables) and [Patterns](#patterns-for-slices-and-lengths) |
| `take`, `skip`, `enumerate`, `rev` | Checked | See [Iterators with adapters](#iterators-with-adapters) |
| `filter`, `filter_map` | Approximated | The lower limit is 0 |
| Combinators, `provide_to`, other arguments than slices | Approximated | Lengths can be any number |
| Loops over slices within each other, `while`, other iterators | Approximated | No upper limit |
| Where ways meet | Approximated | The range contains all of them |
| `#[emits]`, and implementations of services | Trusted | Nobody looks into an implementation |
| `assume_grade`, `untracked` | Trusted | That is what they are for |
| `Depends`, `Argument` in a signature | Checked, without lengths | The effect has to have this grade, and callers learn nothing about their slices from it. That is also true after `assume_grade` |
| `Linear`, `Each` in a signature | Checked | Like every grade. A label without `Depends` stands for any number |
| `Planned`, `Computation` for an own type | Rejected | The field of `Effect` is private, so there is no effect of that type |
| `grade!` and `#[emits]` with a length | Rejected | Errors of the macros |
| `__private::Length`, `Slot`, `Checked`, `called`, `graded`, `depending`, `known`, `fact`, `adapted`, `limited`, `SliceMethods` | Internal | The generated code needs them |
| `Operation::__new`, `Tracked::__new`, `__efekt_track` | Internal | The same |

**Why the internal part is not sealed.** The macros expand in the crate of the user, so the compiler cannot
tell generated code from code that somebody has written. Whatever the macro can name, others can name as well.
A private constructor does not help: a type in `Grade = ...` is a statement without a value. So what is left
is to keep all of it apart from everything that somebody would use by accident. To state a wrong contract about
lengths, a signature has to contain `efekt::__private::Checked`. `Depends` alone, for example from a message of
the compiler, is not enough.

Everything in `efekt::__private`, every name that begins with `__efekt`, and every method that begins with `__`
belongs to the generated code. Using them by hand is not supported, and is like `assume_grade`, but without
saying so.

**Attribute macros below `#[effect]`** receive the generated function after it has been checked. Such a macro can
change anything, for example the order of the parameters. Macros above `#[effect]` only change what is checked.

Code that does not use `env` is outside of all contracts. It can open a file, or block on an effect
with an environment of its own.
