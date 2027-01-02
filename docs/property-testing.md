# Property-based tests

`crates/efekt-testing` generates effectful programs, compiles them, and compares the decision of the
compiler with what the programs do. [Hegel](https://hegel.dev) generates the cases and shrinks the
ones that fail. The crate is internal: nothing that `efekt` publishes depends on it or on Hegel.

[The effect checker](effect-checker.md) describes what is tested here.

## Kinds of tests

| Kind | Where | What it shows |
|---|---|---|
| Unit tests | `src/**` | One function does what it should for the examples in the test |
| Compile-fail tests | `tests/ui` | A program is rejected, with exactly this message |
| Property-based tests | `algebra`, `services`, `metamorphic`, `lifecycle` | A law holds for many random cases |
| Differential tests | `differential`, `crates`, `exhaustive`, `flat`, `results`, `slices`, `stored`, `windows` | The compiler agrees with an independent model of the program |
| Mutation tests | By hand, see below | The other tests notice a bug |
| Formal verification | None of this | A statement holds for every program |

None of these tests is a proof. "No contract was accepted by mistake" means: not in the programs that
were tried.

## Run them

```sh
cargo test -p efekt-testing
EFEKT_TESTING_PROFILE=extended cargo test -p efekt-testing
EFEKT_TESTING_PROFILE=stress cargo test -p efekt-testing
```

| Property | `fast` | `extended` | `stress` |
|---|---|---|---|
| Terms and laws of the arithmetic | 10,000 | 100,000 | 1,000,000 |
| Flows of grades | 1,000 | 10,000 | 100,000 |
| Contracts of random programs | 2,000 | 20,000 | 200,000 |
| The same, for each topic with variables | 500 | 5,000 | 50,000 |
| Programs that run | 480 | 4,800 | 24,000 |
| Pairs of equivalent programs | 600 | 6,000 | 60,000 |
| Programs whose contract is the same for both outcomes | 500 | 4,000 | 40,000 |
| Programs in two crates | 400 | 4,000 | 40,000 |
| Programs in two crates with contracts about lengths | 1,000 | 10,000 | 100,000 |
| Numbers that depend on lengths | 300 | 3,000 | 30,000 |
| Calls of services | 300 | 3,000 | 30,000 |
| Sequences of creating, polling and dropping | 500 | 5,000 | 50,000 |
| Every small program of a certain form | all 40,200 | the same | the same |
| Every small grade with its narrowest contracts | all 5,100 | the same | the same |
| Every small program with two results in variables | one statement in between | two | two |
| Every small statement in a place that is not always passed | all 500 | the same | the same |
| Every small condition about two results in a loop | 576 | all 2,304 | the same |

The contracts of random programs are tried in several languages:

| `Dialect` | Programs |
|---|---|
| `Original` | The expressions of the first version of the generator |
| `Extended` | All loops, conditions and parameters |
| `Outcomes` | Also every kind of `Result`, and contracts with `on_ok` and `on_err` |
| `Locals(topic)` | Also variables that hold a `Result` |

The first three never change, which makes
[versions of the checker comparable](#measure-how-many-correct-contracts-are-accepted). The other
properties with programs also exist for each of these languages.

Each topic has programs of its own, because one that contains everything rarely contains anything in the
right order:

| `Topic` | What the programs do |
|---|---|
| `Forwarding` | Keep a single result, and return, propagate or match it later |
| `Pending` | Keep several results, and look at them in any order, or never |
| `Names` | Use the same names again: in blocks, patterns, arms, loops, macros and as raw identifiers |
| `Intervening` | Perform other operations before they look at a result |
| `Loops` | Create and inspect results in loops with jumps |
| `Combined` | Decide in a loop with `&&` and `\|\|` about results from inside and outside of it |
| `Invalid` | Change variables: `mut`, assignments, exclusive references, tuples, late values |
| `Mixed` | Any of these |

`fast` is the default, so it is part of `cargo test --workspace` and `nix flake check`. Every run tries
the same cases. Choose others with a seed:

```sh
HEGEL_SEED=7 EFEKT_TESTING_PROFILE=extended cargo test -p efekt-testing
```

Add `-- --nocapture` to see how many programs were accepted, rejected and executed.

With 24 cores, `fast` takes a few minutes and `extended` half an hour. `stress` takes two hours if the
test binaries run at the same time. It is worth it: of 400,000 programs, a single one once
showed that a jump counted although `#[cfg]` had removed it. Another time, 8 of 50,000 programs with loops
showed that the effects of an iteration were lost.

Do not start several of these commands at once. A compilation that takes longer than two minutes counts as a
failure, which is possible if the computer is busy with the others.

The tests need no network. They write only into the target directory and remove their programs. Hegel's
database of failures is disabled.

## The central property

> If an execution of a program violates the contract, the program does not compile.

1. `program.rs` draws a program. It knows the scopes, labels and functions at each position, so that
   every program compiles without its contract. An invalid program is a failure of the test.
2. `interpreter.rs` executes the program for each sequence of decisions: whether an operation fails, a
   condition holds or a loop goes on. It uses nothing of `efekt`.
3. `contract.rs` draws a contract that is usually too narrow by one for a single effect. All other
   effects are unlimited, so that the compiler has no other reason to reject the program. With outcomes,
   it is too narrow for only one of them. A violation of `on_err` needs an execution that ends with an
   error, or one whose prefix exceeds both upper limits. With variables, some contracts are right except
   that they confuse the two outcomes.
4. `render.rs` writes the program as Rust, and `compiler.rs` compiles it.

A program with up to 10 decisions and 256 executions is explored completely. Others are explored up to
these limits, and then with 1,000 random sequences of up to 64 decisions, because a loop may need many
iterations to violate its contract. The output tells them apart. A violation that was not found only
makes the test weaker, never wrong.

The interpreter could be wrong too. `the_interpreter_agrees_with_compiled_programs` therefore runs the
programs as plain `async fn`, with `#[effect]`, and with the narrowest contract if the compiler accepts
it. It compares the result and the order of all effects of each execution.

### What counts as a rejection

| Result | Meaning |
|---|---|
| Violated and rejected | Right |
| Fulfilled and accepted | Right |
| Fulfilled but rejected | The checker is more careful than necessary. This is allowed, and counted |
| Violated but accepted | **A bug in the checker** |
| Undecided | Only the contract of another function was rejected |
| Invalid | The compiler reported something else, which is a bug in the generator |

A crash, a timeout or an unknown message never counts as a rejection. `compiler.rs` lists the messages
that do. It ignores a single other one, but only next to such a message: after an error in a function,
the compiler might not know the type of its calls. An error can also hide others, so "accepted" always
means that a crate with this program compiled without any error.

### Measure how many correct contracts are accepted

`cargo test -p efekt-testing --test differential -- --nocapture` prints how many correct contracts the
compiler accepts, separately for the programs that were explored completely, and why it rejects the
others. `precision.rs` finds the reason by asking what somebody would believe who does not know
something:

| Cause | The contract could be violated if |
|---|---|
| `Loops` | a `for` had any number of iterations |
| `Conditions` | each condition could have either result |
| `Calls` | a function did anything that its contract allows, and every operation could fail |
| `Several` | several of these were true |
| `Order` | the operands of a compound assignment were evaluated in the other order |
| `Macros` | The compiler does not see what a macro of the user expands to |
| `Outcomes` | a result in a variable, or one that another function changes, could be `Ok` or `Err` |
| `Names` | `Ok` or `Err` could refer to something else |
| `LoopBody`, `Unknown` | Nothing explains it, so the output shows the program |

To compare two versions, compare the `digest` first. It identifies the programs and contracts, so only
numbers with the same digest belong together:

```sh
git worktree add ../efekt-before COMMIT
cargo test -p efekt-testing --test differential -- --nocapture
EFEKT_TESTING_SOURCE=$PWD/../efekt-before cargo test -p efekt-testing --test differential -- --nocapture
```

These numbers describe the random programs of the generator, which are full of jumps and macros. They
say nothing about the share in real programs.

This is what following results through variables has changed in the profile `extended`, for the same programs
and contracts, with seed 1:

| `Dialect` | Correct contracts | Accepted before | Accepted after |
|---|---|---|---|
| `Original` | 6,732 | 79.5 % | 79.5 % |
| `Extended` | 6,738 | 78.8 % | 78.8 % |
| `Outcomes` | 9,590 | 40.0 % | 40.0 % |
| `Locals(Forwarding)` | 2,602 | 82.8 % | 86.0 % |
| `Locals(Intervening)` | 2,327 | 68.4 % | 74.6 % |
| `Locals(Pending)` | 1,965 | 37.0 % | 47.0 % |
| `Locals(Names)` | 2,311 | 42.6 % | 48.1 % |
| `Locals(Invalid)` | 2,431 | 58.7 % | 61.0 % |
| `Locals(Loops)` | 1,897 | 25.4 % | 37.1 % |
| `Locals(Combined)` | 1,626 | 23.9 % | 34.3 % |
| `Locals(Mixed)` | 2,549 | 35.0 % | 37.5 % |

All of the 57,000 wrong contracts were rejected before and after. 1,096 more of the right ones are accepted,
and 36 fewer. Those are 33 programs with a constant like `one` in `Ok(one)`, two in which `Ok` or `Err` means
something else, and one in which two variables look the same because of a macro.

## The other properties

- **`algebra`** compiles `grade/count.rs` of `efekt` itself, and compares random terms with ordinary
  arithmetic. A flow is accepted exactly if its ranges fit, so this also finds needless rejections. The
  flows contain combinators and branches that depend on the outcome of an operation. The same is done
  for `check_grade`: with random grades, and with every one that consists of up to three compositions.
- **`exhaustive`** tries every expression with two operands, including all compound assignments with
  primitive and overloaded operators. Each operand has an effect, or leaves the block or the function.
  It does the same with every branch and combinator, with statements that `#[cfg]` removes, and with what
  follows an expression. It also contains the smallest programs that an earlier version accepted by
  mistake.

  For loops, it also requires that the narrowest contract is *accepted*: for every way to write a range
  with small limits, for every pair of statements in a body, for every jump in two nested loops, and for
  every `loop` and `while` whose body always leaves it.
- **`results`** does the same for a `Result`: every way to return, match, convert, store and create one,
  with contracts for each outcome. If all outcomes are visible, the narrowest contract has to be
  accepted. Names and patterns that look like something else are part of it: `Ok` for an error, a
  constant like a variable, and a `map` that a trait defines.
- **`stored`** tries every small program with two results in variables: all ways to look at one of them,
  with all statements in between, and with every contract that is right or wrong by one for one outcome.
  If the narrowest contract is rejected, the program has to belong to one of the forms that are known not
  to be followed. It also puts every small statement into every place that the function passes only on some
  ways: a block that a `break` leaves, a branch, a loop, a removed statement, and the alternative of a
  `let … else`. Nothing that is known there may count after it, and no effect may get lost. The last
  programs are loops that decide with `&&` or `||` about two results, one of them from outside.
- **`flat`** writes the same bounds with and without `on_ok` and `on_err`. The functions depend on outcomes
  and call others whose contracts do, and the bounds are of every kind. Both decisions have to be right, and
  the same. Only names that refer to something else can make a difference, because a function without groups
  relies on them only if an outcome decides about its effects. The test prints how many contracts are accepted
  in one form only. To run nothing else: `cargo test -p efekt-testing --test flat -- --nocapture`. Before
  outcomes were followed in such functions, 126 of 2,747 right contracts were only accepted with both groups.
- **`slices`** is about contracts that depend on the lengths of slices. It has a generator and an interpreter
  of its own in `slices.rs`. Each function takes two slices, and can call one in another crate that uses the
  same names for other parameters. Names are used again for the same slice, for the other one, for a part of
  one, and for variables that change. Tuples exchange names, and `#[cfg]` removes some of the new ones. Half of
  the calls are not direct ones: a function without `#[effect]` states the same grade and exchanges the
  arguments, a closure does the same, or a generic function returns the effect. At least half of the functions
  ask for lengths, take slices apart, or use an element that may not exist, so the interpreter also knows that
  a function can panic. Conditions contain `!`, `&&`, `||` and effects, and compare with numbers on both sides of
  `WIDTH`. Some functions ask for more lengths than there are [cases](effect-checker.md#cases-of-the-lengths).
  The interpreter runs a function for all pairs of lengths from 0 to 6, with 40 sequences of decisions
  each. The contract is then wrong by one in a single place, confuses the two slices, or takes the greatest number
  for the exact one. Programs that the compiler accepts also run, and have to do the same as in the interpreter.
  Half of the functions store lengths and conditions in variables with any of the names, match on a slice or its
  length with guards, or visit it with up to three adapters. The interpreter tries the arms one after the
  other, and applies the adapters to a list of elements.

  In another property, each way through a function visits the slice once, with patterns, stored conditions and
  adapters. Sometimes a single place is wrong: a loop is missing, has a `filter` or skips an element. This finds
  mistakes that the property above does not, because nothing else in the function violates the contract. To
  see that, two rules of the checker were broken on purpose. Without the rule that a failed guard says
  nothing about its pattern, 2 of 400 functions were accepted wrongly, and 9 of 400 when a `filter` counted as
  complete. In 1,000 programs, the property above found neither of them.

  A last one writes the same number in different ways, and lets a function do that many operations: exactly the
  contracts that hold for all lengths have to be accepted.
- **`windows`** is about `min`, `saturating_sub` and constants. The functions visit slices with up to three
  adapters, repeat that, pass parts of their slices on, and call a function in another crate. Each limit is a literal
  or a constant, which belongs to a module with two names or to a type. The names of the constants say something
  else than their values. The model, in `windows.rs`, runs the iterators of the standard library on real slices, and
  calculates with their lengths, up to 17 and once more with 150. All limits together are less than that. A contract
  is a guess from the loops, so it is often right for every length, and then one of its limits is changed by one.

  To see what this finds, two rules were broken on purpose. In 1,000 programs, 13 were accepted wrongly when a
  `filter` counted as complete, and 37 when a comparison ignored the first elements.
- **`windows`** is about `min`, `saturating_sub` and constants. The functions visit slices with up to three
  adapters, repeat that, pass parts of their slices on, and call a function in another crate. Each limit is a literal
  or a constant, which belongs to a module with two names or to a type. The names of the constants say something
  else than their values. The model, in `windows.rs`, runs the iterators of the standard library on real slices, and
  calculates with their lengths, up to 17 and once more with 150. All limits together are less than that. A contract
  is a guess from the loops, so it is often right for every length, and then one of its limits is changed by one.

  To see what this finds, two rules were broken on purpose. In 1,000 programs, 13 were accepted wrongly when a
  `filter` counted as complete, and 37 when a comparison ignored the first elements.
- **`metamorphic`** changes programs without changing their meaning, for example with parentheses,
  other labels, or `#[requires]` in reverse. The decision has to stay the same. It also writes the
  iterations of loops one after the other. That has to do the same, and must not be harder to accept.
  With outcomes, it also splits a contract into two equal groups, and takes every result apart with a
  `match` that puts it together again. See [below](#what-has-to-stay-the-same) for variables.
- **`services`** requires services whose accessors can have the same name.
- **`crates`** puts the functions that a program calls into another crate with another name.
- **`lifecycle`** creates, polls and drops effects in any order. It uses the stateful tests of Hegel. Some
  of the effects are loops and retries with contracts for each outcome, and none exceeds its limits, no
  matter when it is dropped.

### What has to stay the same

A change must keep the outcomes and the order of all effects in every execution. That is checked for all
of them. What must happen to the decision depends on the change:

| Change | Decision |
|---|---|
| Give a variable another name | The same. If a macro or a pattern used the name twice, the variable is followed only now, which can also lead to one of the errors about names |
| `let other = result;` before the first use | The same |
| `let kept = f().await; kept` instead of `f().await` | The same |
| Introduce a variable in a block of its own, or in the one around it | The same |
| `if result.is_ok() { 1 } else { 2 }` right after the variable is introduced | The same, unless `Ok` or `Err` means something else in the value |
| Parentheses, blocks, labels, the order of `#[requires]` and of effects | The same |
| List both outcomes although they are equal | Whatever was accepted still is |
| Take a result apart with `match`, and put it together again | Whatever was accepted still is |
| Weaken a contract by one | Whatever was accepted still is |
| Write the iterations of a loop one after the other | Whatever was accepted still is |
| Any other change | Nothing. Only a wrong contract must never be accepted |

For example, `clone()` keeps the outcome of a result, but the checker does not follow it.

## When a test fails

The output contains the number of cases that fail, the first ten of them, the smallest one that was found,
the execution that violates the contract, and a line with `reproduce_failure`. The same command fails again
in the same way.

Read all of them. Only one failure is made smaller, and others can have another cause. `stress` once found two
mistakes in the same test, but showed only the first one. The second one appeared two hours later, when the
first one was corrected.

1. Find out who is wrong. If the interpreter is, `the_interpreter_agrees_with_compiled_programs`
   usually fails as well.
2. Add the smallest program to `earlier_mistakes_do_not_return` in `tests/exhaustive.rs`, and a
   compile-fail test with the message to `crates/efekt/tests/ui`. Both must fail.
3. Fix the checker.

To compare with another version, for example before a fix:

```sh
git worktree add ../efekt-before COMMIT
EFEKT_TESTING_SOURCE=$PWD/../efekt-before cargo test -p efekt-testing --test exhaustive
```

This works for every test except `lifecycle`, which uses the library directly. The build of the other
version stays in `target/tmp`.

## Test another construct

1. Add it to `Expression` in `program.rs`, to `parts`, and to the generator. The simplest alternative
   comes first, because Hegel shrinks towards it.
2. Add it to the interpreter, according to the
   [reference of Rust](https://doc.rust-lang.org/reference/expressions.html) and not to the checker.
3. Add it to the renderer.
4. Break the checker for this construct in a copy, and check that a test notices.

Do not skip the last step. A test of the order of operands once passed with a checker that was wrong,
because its programs were within a loop. That checker did not count iterations, so it rejected all of
them for that reason alone.

A wrong contract has to be as weak as possible: every bound is `unlimited`, except for one that is wrong by
one. If the other bounds are exact, they can hide a mistake. `stored` once tried 28,848 contracts of programs
whose loops lost effects, and the checker accepted none of the wrong ones, because the lost effects also
violated another bound. With weaker contracts, a quarter of those programs was enough to find 260 that were
accepted.

## Mutation tests

Copy the repository, change one rule of the checker in the copy, and point `EFEKT_TESTING_SOURCE` to
it. At least one test has to fail. A mutation that does not compile, a crash and a timeout do not count
as detected. Never commit a mutation.

Give each mutation a new directory, or unpack it with new timestamps. `git archive` gives all files the time
of the commit, so Cargo keeps what it has compiled for the mutation before. Then tests fail for the wrong
reason, and it looks as if they had detected something. A few copies without a mutation in between show that:
all tests have to pass for them.

The last complete run was with commit `770fc8c` and 236 mutations:

| Rules for | Mutations | Examples |
|---|---|---|
| Loops | 59 | One iteration more or less, a `break` that is ignored, unreachable code that counts as code without effects |
| Outcomes | 70 | `Ok` and `Err` exchanged, effects before an error ignored, an unknown outcome that counts as a success, names without a proof |
| Results in variables | 82 | A name that ignores its scope, two results confused, effects forgotten after a block or a jump, an outcome from one way that counts for all, a fast path that compares only a success |
| Everything else | 25 | The order of evaluation, branches, labels, macros, `#[cfg]`, arithmetic, combinators, accessors |

| Detected by | Mutations |
|---|---|
| Fixed programs: the tests of `efekt` and `efekt-macros`, `exhaustive`, `results` and `stored` | 233 |
| Random programs in `fast`: `differential`, `metamorphic`, `algebra`, `crates` and `services` | 173 |
| Neither | 3 |

Nothing can detect the last three:

- An unlabeled `break` ends a labeled block. The compiler rejects such a program (E0695).
- A condition is removed that is always true where it is evaluated.
- The name in `match result { other => … }` is followed although another variable looks the same. The hint
  about the macro that has written a name already tells them apart. If the hint is removed as well,
  the wrong contract of `named` in `graded_stored_names.rs` is accepted.

Seventeen others were not detected at first, and thirteen of them accepted wrong contracts. Among them were
operations before a `panic!` while another result was open, a pair that vanished at the end of a labeled
block, an outcome that was known only within a loop or a removed statement, `matches!` with a guard, a
`mut` in a pattern, and an operation that returns a `&mut Result`. The checker had none of these mistakes,
but no test would have noticed them. Now there is a program for each in `graded_stored_paths.rs`,
`graded_stored_names.rs`, `outcomes.rs` or `stored_outcomes.rs`. What only random programs had detected has a
fixed program, too. One more showed that the generator hardly ever confused the two outcomes of a
variable, which is why some contracts now do that on purpose.

Later runs of `stress` led to more rules, for which the complete run was not repeated. 25 mutations of these
rules were tried with the fixed programs only, and all of them are detected. One was not at first, although
it accepted wrong contracts: a decision counted as one without consequences although its `else` performs an
operation. Another one showed that a test did not test what its name said.
