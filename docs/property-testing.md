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
| Differential tests | `differential`, `crates`, `exhaustive` | The compiler agrees with an independent model of the program |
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
| Programs that run | 240 | 2,400 | 12,000 |
| Pairs of equivalent programs | 600 | 6,000 | 60,000 |
| Programs in two crates | 400 | 4,000 | 40,000 |
| Calls of services | 300 | 3,000 | 30,000 |
| Sequences of creating, polling and dropping | 500 | 5,000 | 50,000 |
| Every small program of a certain form | all 28,200 | the same | the same |

The contracts of random programs are tried in two languages, so there are twice as many: once with the
expressions of the first version of the generator, and once with all of them. The first one never
changes, which makes [versions of the checker comparable](#measure-how-many-correct-contracts-are-accepted).

`fast` is the default, so it is part of `cargo test --workspace` and `nix flake check`. Every run tries
the same cases. Choose others with a seed:

```sh
HEGEL_SEED=7 EFEKT_TESTING_PROFILE=extended cargo test -p efekt-testing
```

Add `-- --nocapture` to see how many programs were accepted, rejected and executed.

With 24 cores, `fast` takes about half a minute and `extended` four minutes. `stress` takes about 40
minutes if the test binaries run at the same time. It is worth it: of 400,000 programs, a single one
showed that a jump counted although `#[cfg]` had removed it.

The tests need no network. They write only into the target directory and remove their programs. Hegel's
database of failures is disabled.

## The central property

> If an execution of a program violates the contract, the program does not compile.

1. `program.rs` draws a program. It knows the scopes, labels and functions at each position, so that
   every program compiles without its contract. An invalid program is a failure of the test.
2. `interpreter.rs` executes the program for each sequence of decisions: whether an operation fails, a
   condition holds or a loop goes on. It uses nothing of `efekt`.
3. `contract.rs` draws a contract that is usually too narrow by one for a single effect. All other
   effects are unlimited, so that the compiler has no other reason to reject the program.
4. `render.rs` writes the program as Rust, and `compiler.rs` compiles it.

A program with up to 10 decisions and 256 executions is explored completely. Others are explored up to
these limits, and then with 1,000 random sequences of up to 64 decisions, because a loop may need many
iterations to violate its contract. The output tells them apart. A violation that was not found only
makes the test weaker, never wrong.

The interpreter could be wrong too. `the_interpreter_agrees_with_compiled_programs` therefore runs the
programs as plain `async fn` and with `#[effect]`, and compares the result and the order of all effects
of each execution.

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
that do. An error can also hide others, so "accepted" always means that a crate with this program
compiled without any error.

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

## The other properties

- **`algebra`** compiles `grade/count.rs` of `efekt` itself, and compares random terms with ordinary
  arithmetic. A flow is accepted exactly if its ranges fit, so this also finds needless rejections.
- **`exhaustive`** tries every expression with two operands, including all compound assignments with
  primitive and overloaded operators. Each operand has an effect, or leaves the block or the function.
  It does the same with every branch and combinator, with statements that `#[cfg]` removes, and with what
  follows an expression. It also contains the smallest programs that an earlier version accepted by
  mistake.

  For loops, it also requires that the narrowest contract is *accepted*: for every way to write a range
  with small limits, for every pair of statements in a body, for every jump in two nested loops, and for
  every `loop` and `while` whose body always leaves it.
- **`metamorphic`** changes programs without changing their meaning, for example with parentheses,
  other labels, or `#[requires]` in reverse. The decision has to stay the same. It also writes the
  iterations of loops one after the other. That has to do the same, and must not be harder to accept.
- **`services`** requires services whose accessors can have the same name.
- **`crates`** puts the functions that a program calls into another crate with another name.
- **`lifecycle`** creates, polls and drops effects in any order. It uses the stateful tests of Hegel.

## When a test fails

The output contains the first failure, the smallest one that was found, the execution that violates the
contract, and a line with `reproduce_failure`. The same command fails again in the same way.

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

## Mutation tests

Copy the repository, change one rule of the checker in the copy, and point `EFEKT_TESTING_SOURCE` to
it. At least one test has to fail. A mutation that does not compile, a crash and a timeout do not count
as detected. Never commit a mutation.

The last time, there were 84 mutations: 59 in the rules for loops and 25 in the order of evaluation,
branches, labels, macros, `#[cfg]`, arithmetic, combinators and accessors. Among those for loops were one
iteration more or less, `..` and `..=` confused, a `break`, `continue`, `return` or `?` that is ignored,
wrong counts of nested loops, and unreachable code that counts as code without effects.

| Result | Mutations |
|---|---|
| Detected by `fast` | 78 |
| Detected only by the tests of `efekt` and `efekt-macros` | 5 |
| Not detected | 1 |

The remaining one lets an unlabeled `break` end a labeled block. The compiler rejects such a `break`
(E0695), so nothing can detect it.

Three of the 78 were not detected at first: a loop whose body always leaves, its last condition, and a
jump in a guard. Two of them made the checker accept contracts that programs violate. There was no such
mistake in the checker itself, but there was no test for it either; now there is one for each.

