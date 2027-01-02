# efekt

An experimental effect system for Rust, inspired by Effect TS, ZIO and Granule, with optional
formal verification through [Verus](https://github.com/verus-lang/verus).

An effect is a lazy, asynchronous computation whose type states its output, its typed error and the
services it needs. The compiler rejects a program that runs an effect without those services. efekt
uses stable Rust, static dispatch and native `async`/`await`. It is `no_std`, does not allocate and
works with any executor, multithreaded or local.

A function can also have a [contract](#limit-how-often-effects-occur), such as "reads once and sends
at most one email". The compiler checks it, also through other functions and crates, and nothing of
it remains at run time. Formal verification is [planned](#planned), not implemented.

## Usage

The crates are not published. The examples below are compiled and run by `cargo test --doc`, with
[pollster](https://docs.rs/pollster) as the executor.

### Write effectful functions

`#[service]` declares a service as an ordinary trait. `#[effect]` turns an `async fn` into a function
that returns an effect, and `#[requires]` states which services it needs. `#[derive(Environment)]`
turns a struct into an environment that provides its fields:

```rust
use efekt::{Environment, effect, service};
use pollster::block_on;

#[derive(Debug, PartialEq)]
pub struct User {
    id: u64,
    active: bool,
}

#[derive(Debug, PartialEq)]
pub struct DatabaseError(u64);

#[derive(Debug, PartialEq)]
pub enum ActivationError {
    AlreadyActive(u64),
    Database(DatabaseError),
}

impl From<DatabaseError> for ActivationError {
    fn from(error: DatabaseError) -> Self {
        Self::Database(error)
    }
}

#[service]
pub trait Database {
    async fn find_user(&self, id: u64) -> Result<User, DatabaseError>;
}

#[service]
pub trait Mailer {
    async fn send_welcome(&self, user: &User);
}

#[effect]
#[requires(Database)]
pub async fn load_user(id: u64) -> Result<User, DatabaseError> {
    env.database().find_user(id).await
}

#[effect]
#[requires(Database, Mailer)]
pub async fn activate_user(id: u64) -> Result<User, ActivationError> {
    let mut user = load_user(id).await?;
    if user.active {
        return Err(ActivationError::AlreadyActive(id));
    }
    user.active = true;
    env.mailer().send_welcome(&user).await;
    Ok(user)
}

struct FixedDatabase;

impl Database for FixedDatabase {
    async fn find_user(&self, id: u64) -> Result<User, DatabaseError> {
        if id == 0 { Err(DatabaseError(id)) } else { Ok(User { id, active: false }) }
    }
}

struct ConsoleMailer;

impl Mailer for ConsoleMailer {
    async fn send_welcome(&self, user: &User) {
        println!("welcome, user {}!", user.id);
    }
}

#[derive(Environment)]
struct App {
    #[provides(Database)]
    database: FixedDatabase,
    #[provides(Mailer)]
    mailer: ConsoleMailer,
}

let app = App { database: FixedDatabase, mailer: ConsoleMailer };

let program = activate_user(42);
assert_eq!(block_on(program.run_with(&app)), Ok(User { id: 42, active: true }));

let program = activate_user(0).provide(app);
assert_eq!(block_on(program.run()), Err(ActivationError::Database(DatabaseError(0))));
```

- Calling `activate_user(42)` only captures the argument. The body runs when the future of the
  program is polled.
- `env` is the environment. `env.database()` borrows the service, without a lookup at run time.
- `load_user(id).await` runs another effect in the same environment, which is borrowed.
- `?` converts errors with `From`, as everywhere in Rust.
- `run_with(&app)` lends an environment to a program. `provide(app)` gives it one to own, which
  leaves a program without requirements that `run()` accepts.

If `activate_user` did not list `Mailer`, or `App` did not provide one, this would
[not compile](#missing-services).

A function without `#[requires]` needs no services. It runs with `run()`, and also within effects
that do need some.

### Await effects and futures

In an effectful function, `.await` accepts effects and futures. The compiler decides by type: an
effect runs in the environment of the function, and a future is awaited as usual. Effects therefore
work in loops, branches and matches like any other async code:

```rust
use std::future::ready;

use efekt::{Environment, effect, service};

#[service]
trait Database {
    async fn find_name(&self, id: u64) -> Option<String>;
}

#[effect]
#[requires(Database)]
async fn load_name(id: u64) -> Result<String, u64> {
    env.database().find_name(id).await.ok_or(id)
}

#[effect]
#[requires(Database)]
async fn load_names(ids: &[u64]) -> Result<Vec<String>, u64> {
    let mut names = Vec::new();
    for id in ids {
        ready(()).await;
        match load_name(*id).await {
            Ok(name) => names.push(name),
            Err(0) => {}
            Err(id) => return Err(id),
        }
    }
    let last = async { load_name(7).run_with(env).await };
    names.push(last.await?);
    Ok(names)
}

impl Database for () {
    async fn find_name(&self, id: u64) -> Option<String> {
        (id > 0).then(|| format!("user {id}"))
    }
}

#[derive(Environment)]
struct App {
    #[provides(Database)]
    database: (),
}

let names = pollster::block_on(load_names(&[1, 0, 2]).run_with(&App { database: () }));
assert_eq!(names.unwrap(), ["user 1", "user 2", "user 7"]);
```

This applies to every `.await` of the function itself. Closures and async blocks borrow the
environment explicitly with `run_with(env)`, as `last` does above. Otherwise a block that only awaits
futures could no longer be spawned. Macros also need `run_with(env)`, except for these standard ones,
which are also recognized with a path such as `std::vec!`:

- `assert!`, `assert_eq!`, `assert_ne!` and their `debug_` variants
- `vec!`, `format!`, `format_args!`, `write!`, `writeln!`
- `print!`, `println!`, `eprint!`, `eprintln!`
- `panic!`, `todo!`, `unimplemented!`, `unreachable!`, `matches!`

`#[effect]` knows them by name, because a macro cannot see where a name comes from. If you import
`std::vec as list`, `list!` needs `run_with(env)`. If you forget it, the program does not compile,
because an effect is not a future.

### Pass effects to effects

An effect that is passed as an argument has to run in the same environment as the function that
receives it. `#[effect(env = "env: R")]` names the environment and its type:

```rust
use efekt::{Computation, Effect, effect};

#[effect]
async fn double(value: u32) -> Result<u32, String> {
    value.checked_mul(2).ok_or_else(|| format!("{value} is too large"))
}

#[effect(env = "env: R")]
async fn or_default<R: Copy, A: Default, E>(
    operation: Effect<impl Computation<R, Output = A, Error = E>>,
) -> Result<A, E> {
    Ok(operation.run_with(*env).await.unwrap_or_default())
}

assert_eq!(pollster::block_on(or_default(double(21)).run()), Ok(42));
assert_eq!(pollster::block_on(or_default(double(u32::MAX)).run()), Ok(0));
```

Only such functions need a bound on `R`. `Copy` is enough for a borrowed environment. An `Arc` needs
`Clone` and `env.clone()`. Neither copies a service.

`#[effect(env = "ctx")]` only chooses another name, for example if a parameter is called `env`.

### Limit how often effects occur

`#[requires]` states which services a function uses. `#[effects]` states what it does with them, and
how often. You define the effects, as ordinary types. `#[emits]` assigns them to the methods of a
service, and the compiler counts them from there:

```rust
use efekt::{effect, service};

pub struct Read;
pub struct Write;
pub struct Email;
pub struct Network;

#[derive(Debug, PartialEq)]
pub struct User {
    id: u64,
    active: bool,
}

#[service]
pub trait Database {
    #[emits(Read)]
    async fn find_user(&self, id: u64) -> Result<User, String>;

    #[emits(Write)]
    async fn save_user(&self, user: &User) -> Result<(), String>;
}

#[service]
pub trait Mailer {
    #[emits(Email, Network)]
    async fn send_welcome(&self, user: &User) -> Result<(), String>;
}

#[effect]
#[requires(Database)]
#[effects(Read = exactly(1))]
pub async fn load_user(id: u64) -> Result<User, String> {
    env.database().find_user(id).await
}

#[effect]
#[requires(Database, Mailer)]
#[effects(Read = exactly(1), Write = at_most(1), Email = at_most(1), Network = at_most(1))]
pub async fn activate_user(id: u64) -> Result<User, String> {
    let mut user = load_user(id).await?;
    if user.active {
        return Ok(user);
    }
    user.active = true;
    env.database().save_user(&user).await?;
    env.mailer().send_welcome(&user).await?;
    Ok(user)
}
# struct Memory;
# impl Database for Memory {
#     async fn find_user(&self, id: u64) -> Result<User, String> { Ok(User { id, active: false }) }
#     async fn save_user(&self, _: &User) -> Result<(), String> { Ok(()) }
# }
# impl Mailer for Memory { async fn send_welcome(&self, _: &User) -> Result<(), String> { Ok(()) } }
# #[derive(efekt::Environment)]
# struct App { #[provides(Database, Mailer)] memory: Memory }
# let user = pollster::block_on(activate_user(1).run_with(&App { memory: Memory }));
# assert_eq!(user, Ok(User { id: 1, active: true }));
```

The body of `activate_user` does not show that `load_user` reads, but its contract has to list `Read`.
It could not send a second email either:

```rust,compile_fail
# use efekt::{effect, service};
# pub struct Read;
# pub struct Email;
# #[service]
# pub trait Mailer { #[emits(Email)] async fn send_welcome(&self, id: u64) -> Result<(), String>; }
#[effect]
#[requires(Mailer)]
#[effects(Email = at_most(1))]
pub async fn welcome_both(first: u64, second: u64) -> Result<(), String> {
    env.mailer().send_welcome(first).await?;
    env.mailer().send_welcome(second).await
}
```

```text
error[E0277]: effect budget exceeded: `Email` is declared as `AtMost<Times<1>>`, but may occur `Times<2>`
  |     env.mailer().send_welcome(second).await
  |     ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^----- exceeds the budget for `Email`
```

Numbers in messages begin with the last digit. `Times<2>` is 2, and `Times<2, Times<1>>` is 12.

| Bound           | Whenever the function returns | At any time |
| --------------- | ----------------------------- | ----------- |
| `exactly(N)`    | `N` occurrences               | At most `N` |
| `at_most(N)`    |                               | At most `N` |
| `at_least(N)`   | `N` or more                   |             |
| `between(M, N)` | `M` or more                   | At most `N` |
| `unlimited`     |                               |             |

**Errors.** An effect occurs when execution reaches its `.await`, whether it succeeds or not. An error
is a normal result, so a contract also holds for it. Because `?` can skip what follows, these two
functions have different contracts:

```rust
# use efekt::{effect, service};
# pub struct Read;
# #[service]
# pub trait Database { #[emits(Read)] async fn find_user(&self, id: u64) -> Result<u64, String>; }
# #[effect]
# #[requires(Database)]
# #[effects(Read = exactly(1))]
# pub async fn load_user(id: u64) -> Result<u64, String> { env.database().find_user(id).await }
#[effect]
#[requires(Database)]
#[effects(Read = between(1, 2))]
async fn load_pair(first: u64, second: u64) -> Result<(u64, u64), String> {
    let first = load_user(first).await?;
    let second = load_user(second).await?;
    Ok((first, second))
}

#[effect]
#[requires(Database)]
#[effects(Read = exactly(2))]
async fn attempt_both(first: u64, second: u64) -> Result<(), String> {
    let _ = load_user(first).await;
    let _ = load_user(second).await;
    Ok(())
}
```

A panic, an endless loop and a cancelled future are not results. The upper limits hold for them too,
but the lower ones do not.

**Successes and errors.** `between(1, 2)` for `load_pair` is right, but imprecise: a success always means
two reads. `on_ok` and `on_err` state what occurs for each outcome:

```rust
# use efekt::{effect, service};
# pub struct Read;
# #[service]
# pub trait Database { #[emits(Read)] async fn find_user(&self, id: u64) -> Result<u64, String>; }
# #[effect]
# #[requires(Database)]
# #[effects(Read = exactly(1))]
# pub async fn load_user(id: u64) -> Result<u64, String> { env.database().find_user(id).await }
#[effect]
#[requires(Database)]
#[effects(on_ok(Read = exactly(2)), on_err(Read = between(1, 2)))]
async fn load_pair(first: u64, second: u64) -> Result<(u64, u64), String> {
    let first = load_user(first).await?;
    let second = load_user(second).await?;
    Ok((first, second))
}

/// After the first `?`, exactly two users have been read.
#[effect]
#[requires(Database)]
#[effects(on_ok(Read = exactly(4)), on_err(Read = between(1, 4)))]
async fn load_two_pairs(first: u64) -> Result<[(u64, u64); 2], String> {
    let left = load_pair(first, first + 1).await?;
    let right = load_pair(first + 2, first + 3).await?;
    Ok([left, right])
}
```

- A contract always has both groups. An effect that only one of them lists must not occur with the
  other outcome, and `on_err()` allows none at all.
- A bound outside of the groups, as in `#[effects(Read = exactly(1), on_ok(…), on_err(…))]`, applies to
  both outcomes. So a contract without groups means the same as before, and both kinds can call each
  other.
- `on_ok` applies wherever the function returns `Ok`, also early. `on_err` applies to each `Err` and `?`.
- Nobody knows the outcome in advance. Until the function returns, the upper limit is the greater one of
  both groups. It also holds for panics and cancelled futures.

This makes retries precise. Here, an error means that all three attempts have failed:

```rust
# use efekt::{effect, service};
# pub struct Network;
# #[service]
# pub trait Remote { #[emits(Network)] async fn send(&self, key: u64) -> Result<String, u16>; }
#[effect]
#[requires(Remote)]
#[effects(on_ok(Network = between(1, 3)), on_err(Network = exactly(3)))]
async fn request_with_retries(key: u64) -> Result<String, u16> {
    for _ in 0..2 {
        match env.remote().send(key).await {
            Ok(response) => return Ok(response),
            Err(_) => {}
        }
    }
    env.remote().send(key).await
}
```

The other place where outcomes matter is a transaction. This function forgets the rollback:

```rust,compile_fail
# use efekt::{effect, service};
# pub struct Begin;
# pub struct Write;
# pub struct Commit;
# pub struct Rollback;
# #[service]
# pub trait Database {
#     #[emits(Begin)] async fn begin(&self);
#     #[emits(Write)] async fn write(&self, balance: u64) -> Result<(), String>;
#     #[emits(Commit)] async fn commit(&self);
#     #[emits(Rollback)] async fn rollback(&self);
# }
#[effect]
#[requires(Database)]
#[effects(
    Begin = exactly(1),
    Write = exactly(1),
    on_ok(Commit = exactly(1)),
    on_err(Rollback = exactly(1)),
)]
async fn set_balance(balance: u64) -> Result<(), String> {
    env.database().begin().await;
    env.database().write(balance).await?;
    env.database().commit().await;
    Ok(())
}
```

```text
error[E0277]: effect count mismatch on error: `Rollback` is declared as `Exactly<Times<1>>`, but occurs between `Times<0>` and `Times<0>`
  |     env.database().write(balance).await?;
  |                                        ^ the function can return `Err` here
```

The contract is about counts. It does not say that the rollback comes last, that it belongs to the same
transaction, or that the database does it. And a future that is dropped in the middle does neither.
[`examples/outcomes`](examples/outcomes) contains the correct version and both kinds of examples with
their tests.

The compiler has to see which outcome a value has. It does for these:

| Code                                                          | Outcome                                    |
| ------------------------------------------------------------- | ------------------------------------------ |
| `Ok(…)`, `Result::Err(…)`                                     | Known. The compiler checks that nothing else has this name |
| `load().await`                                                | What the contract of `load` says for each  |
| `load().await?`                                               | Continues with a success, returns an error |
| `match`, `if let`, `let … else` and `while let` with these    | Each branch continues with its own outcome |
| `if … else`, `match`, `{ … }` as the result                   | That of each branch                        |
| `.map(…)`, `.map_err(…)`, `.inspect(…)`, `.inspect_err(…)`    | That of the original, if the argument is a closure or a function |
| `let result = load().await;`, and later `result` in any of these | That of the operation                    |
| `result.is_ok()`, `result.is_err()`, `matches!(result, Ok(_))` as a condition | Each branch continues with its own outcome |

Everything else can be either: the result of another function or method, and what a macro returns. Both
groups apply then, so this is safe, but a correct contract might be rejected. Return such a value as
`Ok(value?)` instead.

**Results in variables.** An operation has its effects when it is awaited, and a variable remembers
which outcome they belong to. Other operations can follow before the function looks at it:

```rust
# use efekt::{effect, service};
# pub struct Read;
# pub struct Log;
# #[service]
# pub trait Database {
#     #[emits(Read)] async fn find_user(&self, id: u64) -> Result<u64, String>;
#     #[emits(Log)] async fn log(&self, event: &str);
# }
# #[effect]
# #[requires(Database)]
# #[effects(on_ok(Read = exactly(2)), on_err(Read = between(1, 2)))]
# async fn load_pair(id: u64) -> Result<(u64, u64), String> {
#     Ok((env.database().find_user(id).await?, env.database().find_user(id + 1).await?))
# }
/// Loads both pairs before it looks at either of them.
#[effect]
#[requires(Database)]
#[effects(on_ok(Read = exactly(4)), on_err(Read = between(2, 4)))]
async fn compare(left: u64, right: u64) -> Result<bool, String> {
    let left = load_pair(left).await;
    let right = load_pair(right).await;
    Ok(left? == right?)
}

/// Writes to the log only after an error, and returns the result that it has kept.
#[effect]
#[requires(Database)]
#[effects(
    on_ok(Read = exactly(2)),
    on_err(Read = between(1, 2), Log = exactly(1)),
)]
async fn load_and_log(id: u64) -> Result<(u64, u64), String> {
    let pair = load_pair(id).await;
    if let Err(error) = &pair {
        env.database().log(error).await;
    }
    pair
}
```

- Looking at a result is no effect, no matter how often. `?`, `match`, `if let` and `is_ok()` only tell
  which outcome it is.
- `let other = result;` and `let other = &result;` are the same result, with the same outcome. So is
  the variable that a pattern introduces, as in `match result { other => … }`, and the value of a block.
- Another variable with the same name is another result. What counts is the variable that Rust uses,
  not its name. In a loop, each iteration has results of its own.
- A result that nobody looks at counts with both outcomes. This does not undo its effects.
- `let other = match result { Ok(…) => Ok(…), Err(…) => Err(…) };` has the outcome of `result`, or the
  opposite one if the branches are the other way around.

A variable has no known outcome if it is `mut`, if it is declared without a value, or if a tuple or
another pattern introduces it. This is safe as well: its effects count for both groups. The
[limits](#what-does-not-work-with-a-contract) list what else is not followed.
[`workflows.rs`](examples/outcomes/src/workflows.rs) contains more examples, among them a transaction,
a retry and a loop.

**Outcomes without `on_ok` and `on_err`.** What a function does can depend on an outcome although its own
contract is the same for both. This one reads four times if the batch is complete, and twice if not:

```rust
# use efekt::{effect, service};
# pub struct Read;
# #[service]
# pub trait Database {
#     #[emits(Read)] async fn find_user(&self, id: u64) -> Result<u64, String>;
# }
# #[effect]
# #[requires(Database)]
# #[effects(on_ok(Read = exactly(4)), on_err(Read = exactly(1)))]
# async fn load_batch() -> Result<u64, String> {
#     let first = env.database().find_user(0).await?;
#     for id in 1..4 { let _ = env.database().find_user(id).await; }
#     Ok(first)
# }
#[effect]
#[requires(Database)]
#[effects(Read = at_most(4))]
async fn load_batch_or_user() -> Result<u64, String> {
    let batch = load_batch().await;
    if batch.is_err() {
        return env.database().find_user(7).await;
    }
    batch
}
```

`on_ok(Read = at_most(4)), on_err(Read = at_most(4))` means the same, and is accepted for the same functions.
The compiler only follows outcomes in functions whose effects depend on them. All others compile as fast as
without this.

**Branches.** After an `if` or `match`, the compiler continues with the range that covers all
branches that can reach this point. It does not remember which one it was, except that it still
knows which effects belong to which outcome of a variable that the function looks at later.

**Loops.** The compiler multiplies if the number of iterations is part of the code:

```rust
# use efekt::{effect, service};
# pub struct Read;
# pub struct Write;
# #[service]
# pub trait Database {
#     #[emits(Read)] async fn find_user(&self, id: u64) -> Result<u64, String>;
#     #[emits(Write)] async fn save_user(&self, id: u64) -> Result<(), String>;
# }
const BATCH: u64 = 5;

/// Loads the whole batch, also if some users are missing.
#[effect]
#[requires(Database)]
#[effects(Read = exactly(5))]
async fn load_batch(first: u64) -> Result<Vec<u64>, String> {
    let mut users = Vec::new();
    for offset in 0..BATCH {
        users.extend(env.database().find_user(first + offset).await);
    }
    Ok(users)
}

/// Loads two batches. If the first one fails, `?` ends the function after five reads.
#[effect]
#[requires(Database)]
#[effects(Read = between(5, 10))]
async fn load_two_batches(first: u64) -> Result<Vec<u64>, String> {
    let mut users = load_batch(first).await?;
    users.extend(load_batch(first + BATCH).await?);
    Ok(users)
}

/// Tries up to four times.
#[effect]
#[requires(Database)]
#[effects(Write = between(1, 4))]
async fn save_with_retries(user: u64) -> Result<(), String> {
    for _ in 0..=3 {
        if env.database().save_user(user).await.is_ok() {
            return Ok(());
        }
    }
    Err("unavailable".to_owned())
}

/// Visits three records with two fields each, and saves some of them.
#[effect]
#[requires(Database)]
#[effects(Read = exactly(6), Write = at_most(3))]
async fn repair() -> Result<(), String> {
    for record in [10, 20, 30] {
        let mut sum = 0;
        for field in 0..2 {
            sum += env.database().find_user(record + field).await.unwrap_or(0);
        }
        if sum == 0 {
            continue;
        }
        let _ = env.database().save_user(sum).await;
    }
    Ok(())
}
```

These are the loops whose iterations it knows:

| Loop                                                  | Iterations                                         |
| ----------------------------------------------------- | -------------------------------------------------- |
| `for id in 0..4`, `2..6`, `1..=4`, `-2..2`            | 4. Suffixes and other notations make no difference |
| `for id in 4..4`, `5..2`                              | None, so nothing in the loop occurs                |
| `for id in 0..(2 + 3)`, `0..2 * BATCH`                | The result of `+`, `-`, `*`, `/` and `%`           |
| `for id in 0..BATCH`, `1..=limits::MAX`, `0..u8::MAX` | The value of the constant, in any crate            |
| `for id in [1, 2, 3]`                                 | The number of elements                             |
| `for id in ids`, `ids.iter()`, `0..ids.len()`         | `ids.len()`, if [the contract depends on a length](#count-once-for-each-element) |
| `for id in ids.iter().take(10)`                       | [At most 10](#visit-only-some-of-the-elements), whatever the contract depends on |

The compiler evaluates the constants, so they can be as complex as you like. A range with constants has
to contain at least one literal, like the `0` in `0..BATCH`. More than 10,000,000,000 iterations count
as unknown.

All others can have any number of iterations: `while`, `loop`, and `for` with another variable, a generic
parameter, a function call, or an iterator of an own type. An operation in
such a loop needs `unlimited` or `at_least(N)`, unless the loop ends right after it:

```rust
# use efekt::{effect, service};
# pub struct Read;
# #[service]
# pub trait Database { #[emits(Read)] async fn find_user(&self, id: u64) -> Result<u64, String>; }
#[effect]
#[requires(Database)]
#[effects(Read = at_most(1))]
async fn load_first_even(ids: &[u64]) -> Result<Option<u64>, String> {
    for id in ids {
        if id % 2 == 0 {
            return Ok(Some(env.database().find_user(*id).await?));
        }
    }
    Ok(None)
}
```

`break`, `continue`, `return` and `?` count where they are, also with labels and within nested loops.
A loop that can end early has a lower limit of what happens until then:

```rust,compile_fail
# use efekt::{effect, service};
# pub struct Read;
# #[service]
# pub trait Database { #[emits(Read)] async fn find_user(&self, id: u64) -> Result<u64, String>; }
#[effect]
#[requires(Database)]
#[effects(Read = exactly(4))]
async fn load_until_missing() -> Result<u64, String> {
    let mut sum = 0;
    for id in 0..4 {
        sum += env.database().find_user(id).await?;
    }
    Ok(sum)
}
```

```text
error[E0277]: effect count mismatch: `Read` is declared as `Exactly<Times<4>>`, but occurs between `Times<1>` and `Times<4>`
  |         sum += env.database().find_user(id).await?;
  |                                                  ^ the function can end here
```

`between(1, 4)` is right here.

#### Count once for each element

A number can depend on the lengths of slices. The compiler checks the contract for every length,
including 0, and nothing counts at run time:

```rust
use efekt::{effect, service};

pub struct Read;
pub struct Write;
pub struct Network;

pub struct Item { id: u64, notify: bool }

#[service]
pub trait Database {
    #[emits(Read)]
    async fn read(&self, id: u64) -> Result<u64, String>;
    #[emits(Write)]
    async fn write(&self, id: u64) -> Result<(), String>;
}

#[service]
pub trait Mailer {
    #[emits(Network)]
    async fn send(&self, id: u64) -> Result<(), String>;
}

#[effect]
#[requires(Database, Mailer)]
#[effects(
    Read = exactly(items.len()),
    Write = exactly(items.len() * 2),
    Network = at_most(items.len() + 1),
)]
async fn process(items: &[Item]) -> Result<(), String> {
    for item in items {
        let _ = env.database().read(item.id).await;
        let _ = env.database().write(item.id).await;
        let _ = env.database().write(item.id).await;
        if item.notify {
            let _ = env.mailer().send(item.id).await;
        }
    }
    Ok(())
}

/// Stops at the first error, so there can be fewer reads, or none at all if the slice is empty.
#[effect]
#[requires(Database)]
#[effects(on_ok(Read = exactly(ids.len())), on_err(Read = at_most(ids.len())))]
async fn read_all(ids: &[u64]) -> Result<u64, String> {
    let mut sum = 0;
    for id in ids {
        sum += env.database().read(*id).await?;
    }
    Ok(sum)
}

/// Callers use the lengths of their own slices, whatever the parameters of the other function are called.
#[effect]
#[requires(Database)]
#[effects(Read = at_most(2 * users.len() + orders.len()))]
async fn read_groups(users: &[u64], orders: &[u64]) -> Result<u64, String> {
    Ok(read_all(orders).await? + read_all(users).await? + read_all(users).await?)
}
```

- **What can be counted.** Parameters that are written as `name: &[T]`, without `mut`. The same goes for
  `[T; N]`, `&[T; N]`, `Vec<T>` and `&Vec<T>`, where `Vec` needs the feature `alloc`. Such a function can
  have up to 12 parameters, none of them with `impl Trait` or `#[cfg]`.
- **Numbers.** Literals, [constants](#limit-a-length), `name.len()`, `+`, and `*` with a literal or a constant on
  one side. They can occur in every bound: `exactly(users.len() + orders.len())`,
  `between(ids.len(), ids.len() * 2)`. The order and the spelling make no difference. `-`, `/`, `%` and the
  product of two lengths are errors. `min` and `saturating_sub` [limit a length](#limit-a-length).
- **Comparison.** One number is at most another one only if that is true for all lengths. So `1` is not at
  most `ids.len()`, because the slice could be empty, unless
  [the function asks for that](#ask-for-the-length). Two slices never have the same length just because their
  names or types look alike.
- **Loops.** `for id in ids`, `for id in ids.iter()` and `for index in 0..ids.len()` run once for each
  element. Loops with a known number of iterations can be around and within them. A loop over a slice within
  another one has no upper limit that could be written down, so it needs `unlimited` or `at_least`, unless
  a `take` limits one of them: `at_most(users.len() * 10)`.
- **Names.** After `let all = ids;`, both names mean the same slice. Whatever else has the name `ids`
  does not count as the slice, such as an inner variable, or one that is `mut`.
- **Calls.** If the contract of another function depends on a length, call and await it directly, as in
  `read_all(users).await`, with a parameter of the own function or [a part of it](#ask-for-the-length). For
  anything else, as in `read_all(&all_users())`, a combinator or a closure, the compiler only knows that the
  effects can occur any number of times. The function can be in another crate. But it has to be the one with
  `#[effect]`: if another function returns its effect, nobody knows which slices that function has passed on.
  Calling that one with your slices is an error, even if its signature contains the same grade.

If a contract is wrong, the compiler shows the numbers as types. `items_len` stands for `items.len()`:

```rust,compile_fail
# use efekt::{effect, service};
# pub struct Read;
# #[service]
# pub trait Database { #[emits(Read)] async fn read(&self, id: u64) -> Result<u64, String>; }
#[effect]
#[requires(Database)]
#[effects(Read = at_most(ids.len()))]
async fn read_all_and_one_more(ids: &[u64]) -> Result<(), String> {
    for id in ids {
        env.database().read(*id).await?;
    }
    env.database().read(0).await?;
    Ok(())
}
```

```text
error[E0277]: effect budget exceeded: `Read` is declared as `AtMost<Linear<Times<0>, Each<ids_len, Times<1>>>>`, but may occur `Linear<Times<1>, Each<ids_len, Times<1>>>`
  |     env.database().read(0).await?;
  |     ^^^^^^^^^^^^^^^^^^^^^^^^^^^^ exceeds the budget for `Read`
```

The declared number is `0 + 1 * ids.len()`, and the other one is `1 + 1 * ids.len()`. Within a loop, a third
part is subtracted: `Linear<Times<1>, Each<ids_len, Times<1>>, Times<1>>` is the limit before the last
iteration is complete.

#### Limit a length

`min` and `saturating_sub` have the same meaning in a contract as in Rust. So a contract can say exactly what a
loop with `skip` and `take` does, for every length:

```rust
use efekt::{effect, service};

pub struct Read;

#[service]
pub trait Database { #[emits(Read)] async fn read(&self, id: u64) -> Result<u64, String>; }

pub const OFFSET: usize = 10;
pub const PAGE_SIZE: usize = 20;

#[effect]
#[requires(Database)]
#[effects(Read = exactly(ids.len().saturating_sub(OFFSET).min(PAGE_SIZE)))]
pub async fn read_page(ids: &[u64]) -> Result<(), String> {
    for id in ids.iter().skip(OFFSET).take(PAGE_SIZE) {
        let _ = env.database().read(*id).await;
    }
    Ok(())
}

/// The first page and everything after it are the whole slice.
#[effect]
#[requires(Database)]
#[effects(Read = exactly(ids.len()))]
async fn read_in_groups(ids: &[u64]) -> Result<(), String> {
    for id in ids.iter().take(PAGE_SIZE) {
        let _ = env.database().read(*id).await;
    }
    for id in ids.iter().skip(PAGE_SIZE) {
        let _ = env.database().read(*id).await;
    }
    Ok(())
}

/// The function that is called can be in another crate. This contract has the values, and that one the names.
#[effect]
#[requires(Database)]
#[effects(Read = exactly(old.len().saturating_sub(10).min(20) + new.len().saturating_sub(10).min(20)))]
async fn read_pages(old: &[u64], new: &[u64]) -> Result<(), String> {
    let _ = read_page(new).await;
    let _ = read_page(old).await;
    Ok(())
}
```

- **Where they can be.** After a length, or after a number with a single length: `(ids.len() * 2 + 1).min(20)`.
  Limits can follow each other, and the results can be added and multiplied by a number. `min` and `saturating_sub`
  take a literal, a constant, or a sum or product of them. Two lengths cannot be compared, as in
  `a.len().min(b.len())`. With `a.len() + b.len()`, apply the limit to each of them.
- **No contract is an approximation.** `ids.len().min(10) + ids.len().saturating_sub(10)` is the same number as
  `ids.len()`. If two numbers are not the same for every length, the compiler notices.
- **Constants** are names of type `usize`: `PAGE_SIZE`, `limits::PAGE_SIZE`, `Limits::PAGE_SIZE`, one with another name
  after `use … as …`, or one of another crate. The compiler evaluates them, so they can be calculated. Callers only get
  the value, and the constant can be private. A constant can have up to 10 digits.
- **Names that are no constants.** A parameter and a variable are errors, as is a parameter of a generic function or
  `impl`. Instead of `Self::LIMIT`, write the name of the type.

In a message, a limit is a list. `First<N, K, R>` says that each of the first `N` elements counts `K`, and `R` is for
those after them. So `First<Times<0, Times<2>>, Times<1>, Times<0>>` means "at most 20 elements, once for each", because
the last digit comes first in `Times<0, Times<2>>`.

[`examples/symbolic-effects`](examples/symbolic-effects) uses such contracts across two crates.

#### Ask for the length

If the contract depends on the length of a slice, the compiler also uses what the function finds out about
it. Nothing of this exists at run time:

```rust
# use efekt::{effect, service};
# pub struct Read;
# #[service]
# pub trait Database { #[emits(Read)] async fn read(&self, id: u64) -> Result<u64, String>; }
/// After the `return`, there is an element. So one read is at most `ids.len()`.
#[effect]
#[requires(Database)]
#[effects(Read = at_most(ids.len()))]
async fn read_first(ids: &[u64]) -> Result<Option<u64>, String> {
    if ids.is_empty() {
        return Ok(None);
    }
    env.database().read(ids[0]).await.map(Some)
}

/// A loop over a slice only runs if there is an element, even if it ends right after that.
#[effect]
#[requires(Database)]
#[effects(Read = at_most(ids.len()))]
async fn find_first(ids: &[u64]) -> Result<Option<u64>, String> {
    for id in ids {
        if let Ok(value) = env.database().read(*id).await {
            return Ok(Some(value));
        }
    }
    Ok(None)
}

/// The head and the tail together are the whole slice.
#[effect]
#[requires(Database)]
#[effects(Read = exactly(ids.len()))]
async fn read_all(ids: &[u64]) -> Result<usize, String> {
    let Some((head, tail)) = ids.split_first() else {
        return Ok(0);
    };
    let mut found = usize::from(env.database().read(*head).await.is_ok());
    for id in tail {
        found += usize::from(env.database().read(*id).await.is_ok());
    }
    Ok(found)
}

/// The tail is a slice like any other, also for a function with a contract of its own.
#[effect]
#[requires(Database)]
#[effects(Read = at_most(ids.len() + 1))]
async fn read_first_again(ids: &[u64]) -> Result<(), String> {
    let _ = env.database().read(ids[0]).await;
    read_all(&ids[1..]).await?;
    read_first(&ids[..1]).await?;
    Ok(())
}
```

| The compiler uses | As long as |
| --- | --- |
| `ids.is_empty()`, and `ids.len()` with `==`, `!=`, `<`, `<=`, `>` or `>=` | the other side is a literal |
| `!`, `&&` and `\|\|` of them, in `if` and `while` | |
| `let count = ids.len();`, `let is_empty = ids.is_empty();`, and other names for these variables | [the variable is not `mut`](#store-what-the-function-finds-out) |
| `if let`, `let … else`, `while let` and `match` with `ids.first()`, `ids.last()`, `ids.get(2)`, `ids.split_first()` and `ids.split_last()` | the patterns are `Some(…)`, `None`, `_` or a name |
| The same with `ids` itself, and patterns such as `[]`, `[first]`, `[head, tail @ ..]` and `[first, .., last]` | [see below](#match-on-a-slice-or-its-length) |
| `match ids.len()` with `0`, `1 \| 2`, `3..=5`, `6..9`, `9..`, `_` or a name | the limits are literals |
| `ids[2]`, and `ids.split_at(2)`, which panic without enough elements | the position is a literal |
| `&ids[..]`, `&ids[1..]`, `&ids[..3]`, `&ids[1..3]` and `&ids[..=2]` | the limits are literals |

- **Parts.** The variables in `let tail = &ids[1..];`, `Some((head, tail))` and
  `let (left, right) = ids.split_at(2);` have known lengths, and can be divided again. A part can be used in a
  loop and in a call, just like the slice itself.
- **No negative lengths.** `&ids[1..]` has `ids.len() - 1` elements. If there is none, the function panics at
  this place, so nothing after it counts for an empty slice. Everything before it does. A contract cannot
  contain a `-`, because `ids.len() - 1` would mean nothing for an empty slice. Use `ids.len().saturating_sub(1)`.
- **Only the slices of the contract.** What the function finds out about other slices has no influence, and
  neither have parts of them. If a contract consists of numbers like `at_most(1)`, nothing changes.
- **Separate slices.** `left.len() == right.len()` says nothing about either of them. The compiler never
  learns how two lengths are related.
- **Messages.** They say for which lengths the contract is wrong. `ids_len_is_0` is the case of an empty
  slice, and `Linear<Times<1>, Each<ids_len_minus_1, Times<1>>>` is the length of all others: one, and
  `ids.len() - 1` more. If a contract is wrong for several lengths, there is an error for each of them.

##### Store what the function finds out

A variable keeps its meaning. The compiler follows `let` with a single name, also through blocks, shadowing and
other names:

```rust
# use efekt::{effect, service};
# pub struct Read;
# #[service]
# pub trait Database { #[emits(Read)] async fn read(&self, id: u64) -> Result<u64, String>; }
#[effect]
#[requires(Database)]
#[effects(Read = at_most(ids.len()))]
async fn read_first_if(ids: &[u64], is_allowed: bool) -> Result<Option<u64>, String> {
    let count = ids.len();
    let can_read = count > 0 && is_allowed;
    if can_read {
        return env.database().read(ids[0]).await.map(Some);
    }
    Ok(None)
}
```

- **Evaluated once.** An effect in `let is_found = !ids.is_empty() && env.database().read(ids[0]).await.is_ok();`
  occurs there, and never again where `is_found` is used. The variable then only says something about the length:
  if it is true, there is an element. Whether the operation has succeeded is not known later.
- **Nothing is calculated.** `ids.len() - 1`, `count / 2`, `count as u32` and `count.min(3)` can be any number,
  because integers can overflow. For the rest of a slice, use `&ids[1..]` or a pattern, and its `len()`.
- **Everything else is unknown.** That includes variables with `mut` or `ref`, those that get their value later,
  patterns such as `let (count, _) = …;`, and variables below a `#[cfg]`.

##### Match on a slice or its length

```rust
# use efekt::{effect, service};
# pub struct Read;
# #[service]
# pub trait Database { #[emits(Read)] async fn read(&self, id: u64) -> Result<u64, String>; }
#[effect]
#[requires(Database)]
#[effects(Read = exactly(ids.len()))]
async fn read_ends_first(ids: &[u64]) -> Result<(), String> {
    match ids {
        [] => {}
        [only] => {
            let _ = env.database().read(*only).await;
        }
        [first, others @ .., last] => {
            let _ = env.database().read(*first).await;
            let _ = env.database().read(*last).await;
            for id in others {
                let _ = env.database().read(*id).await;
            }
        }
    }
    Ok(())
}
```

- **In order.** An arm is for the lengths that no arm before it has taken.
- **Elements can decide.** `[0, rest @ ..]` only matches some of the slices with an element. So the next arm can be
  for every length, including those. The same is true for an arm with a guard.
- **Names of constants** in a pattern are no variables. `[FIRST, ..]` counts like `[0, ..]`, and a constant as a
  length can be any number here.

##### Visit only some of the elements

`take`, `skip`, `enumerate`, `rev`, `filter` and `filter_map` of the standard library can follow `ids.iter()`, a range
or any other iterator, in any order:

```rust
# use efekt::{effect, service};
# pub struct Read;
# #[service]
# pub trait Database { #[emits(Read)] async fn read(&self, id: u64) -> Result<u64, String>; }
/// The contract does not depend on a length. `take` is enough for an upper limit, and a constant would be as well.
#[effect]
#[requires(Database)]
#[effects(Read = at_most(10))]
async fn read_second_page(ids: &[u64]) -> Result<(), String> {
    for (_, id) in ids.iter().enumerate().skip(10).take(10) {
        env.database().read(*id).await?;
    }
    Ok(())
}

/// Together, both loops visit each element once.
#[effect]
#[requires(Database)]
#[effects(Read = exactly(ids.len()))]
async fn read_latest_last(ids: &[u64]) -> Result<(), String> {
    for id in ids.iter().take(10) {
        let _ = env.database().read(*id).await;
    }
    for id in ids.iter().skip(10).rev() {
        let _ = env.database().read(*id).await;
    }
    Ok(())
}
```

- **Numbers are literals or constants**, as in `take(10)` and `take(PAGE_SIZE)`. With a variable, `take` has no known
  limit. In a function whose contract contains `unlimited`, constants only have a value if the contract names one.
- **Names with a single letter**, as in `take(N)`, are not followed, because they are mostly parameters of an `impl`.
  If such a parameter has a longer name, the compiler reports that "generic parameters may not be used in const
  operations". Store it in a variable before the loop, as in `let size = SIZE;`. The loop has no known limit then.
- **`filter` and `filter_map`** can leave out every element. So they only keep the upper limit.
- **Methods have to be those of `Iterator`.** If a method with the name `take` belongs to an own type or trait, its
  loop has no limit, or the compiler reports an error. The loop itself always runs as written.
- **No other methods.** After `map`, `chain`, `step_by`, `zip` or `by_ref`, the number of elements is unknown, unless
  a `take` comes later.

**Unknown effects.** A function without `#[effects]` works as before, and nothing is known about it.
This is not the same as `#[effects()]`, which allows no effects. A function with a contract cannot
await an unknown effect or an ordinary future. That is an error, not an assumption:

```rust,compile_fail
# use efekt::effect;
#[effect]
async fn refresh() -> Result<(), String> {
    Ok(())
}

#[effect]
#[effects()]
async fn start() -> Result<(), String> {
    refresh().await
}
```

```text
error[E0277]: cannot establish the effect count: ungraded operation inside a graded function
  |     refresh().await
  |     ^^^^^^^^^^----- nothing is known about the effects of this operation
  = note: an effect has a grade if its function has `#[effects(...)]`, or if its signature states a `Grade`
```

If a future has nothing to do with the effects that you track, say so with `untracked`:

```rust
use std::future::ready;

use efekt::{effect, untracked};

#[effect]
#[effects()]
async fn wait() -> Result<u32, String> {
    Ok(untracked(ready(42)).await)
}
```

**Effects without the macro.** Combinators keep what is known about their parts. `grade!` writes a
contract as a type, and `check_grade` compares an effect with it:

```rust
use efekt::{Computation, Effect, effect, grade, service};

pub struct Read;

#[service]
pub trait Database {
    #[emits(Read)]
    async fn find_user(&self, id: u64) -> Result<u64, String>;
}

#[effect]
#[requires(Database)]
#[effects(Read = exactly(1))]
pub async fn load_user(id: u64) -> Result<u64, String> {
    env.database().find_user(id).await
}

type ReadTwice = grade!(Read = between(1, 2));

pub fn load_either<R: HasDatabase>(
    first: u64,
    second: u64,
) -> Effect<impl Computation<R, Output = u64, Error = String, Grade = ReadTwice>> {
    load_user(first).or_else(move |_| load_user(second)).check_grade()
}
```

| Effect                             | Grade                                                        |
| ---------------------------------- | ------------------------------------------------------------ |
| `succeed`, `fail`                  | No effects                                                   |
| `from_fn`, `from_async`, `from_env` | Unknown, because the closure can do anything                |
| `map`, `map_err`, `provide`        | That of the original effect                                  |
| `and_then`, `zip`                  | That of the first effect, then that of the second if it succeeds |
| `or_else`                          | That of the first effect, then that of the second if it fails |
| `check_grade()`                    | The contract in the signature, if the compiler can prove it  |
| `assume_grade()`                   | The contract in the signature, **without a check**           |

An effect that a function receives as an argument states its grade in the same way. The function runs
it with `env.provide_to(effect).await`.

**Across crates.** The contract is part of the type that a function returns, so callers in other
crates see it, and nothing else about the body. Effects are compared as types: a renamed import, a
re-export or an alias is the same effect, and another type with the same name is not.
[`examples/graded-effects`](examples/graded-effects) spreads labels, services, domain, workflows and a
program over five crates.

#### What a contract guarantees

There are four kinds of statements, and only two of them are checked:

| Statement                                            | Checked by                                    |
| ---------------------------------------------------- | --------------------------------------------- |
| `#[requires(Database)]`: the function uses it        | The compiler                                  |
| `#[effects(Read = exactly(1))]`: this is how often   | The compiler, given the statements below      |
| `#[emits(Read)]`, `untracked`, `assume_grade`        | Nobody. These are what everything builds on   |
| `#[effects(Read = exactly(ids.len()))]`: once for each element | The compiler, in the same way       |
| "Reads once for each page that the server has"       | Nobody yet, see [planned](#planned)           |

If `find_user` reads twice, every contract that depends on `#[emits(Read)]` is wrong. An
implementation of a service also must not do anything before its future is polled.

A contract covers the services in `env` and everything that the function awaits. It is no sandbox:
any Rust function can open a file, or block on an effect with an environment of its own. What the
compiler does rule out is that a function *accidentally* gets around its contract. In a function with
`#[effects]`, `env` is not the environment, but an object with the same accessors, whose methods
return operations. Only an `.await` of that function can perform them. Running effects by hand with
`run_with(env)`, passing `env` or a service to a helper, and awaiting operations in an async block or
in a macro do not compile.

The compiler reports all of this in `cargo check`, and in generic functions without a caller.
[`docs/effect-checker.md`](docs/effect-checker.md) describes how the checker works, and what its
correctness depends on.

A contract never changes what a function does. Macros run where they are, as in a function without
`#[effects]`: they can declare variables for the code after them, expand to a place, as in
`field!(state.count) += 1`, and move a variable only sometimes. This also goes for macros that the
compiler does not know anything about, such as those of a logging library.

#### What does not work with a contract

The compiler rejects these, and accepts them in functions without `#[effects]`:

- `.await` in the arguments of a macro, or in a match guard. Bind the result to a variable first.
- Macros that contain a `return`, `?` or `break`, such as `bail!`. A copy of each macro in a closure, which
  never runs, proves that there is none. So `vec![Box::new(|x| x)]` has to compile without the type that is
  expected of it, and a macro cannot initialize a variable that is declared without a value, or implement a
  trait for a type outside of the function.
- Macros that replace a variable whose length or outcome the contract relies on, if the code after them uses
  that name. The error is `does not live long enough`, and shows where the macro declares the other variable.
  Write the `let` yourself, or choose another name:

  ```rust,ignore
  let count = items.len();
  replace!(count);              // declares `let count = 5;`
  for index in 0..count { … }   // error: `count` does not live long enough
  ```
- Functions that call themselves. They need a `Box`, which hides the grade. `assume_grade` can state
  it.
- More than three compound assignments such as `a[x.await?] += y.await?` within each other. The types
  decide which side is evaluated first, so the contract has to hold for both orders. Bind one side to
  a variable first.
- Methods of services without `#[emits]`. `#[emits()]` states that a method has no effects.

Some correct contracts are rejected as well, because the compiler only sees the shape of the code:

- Two conditions are independent of each other, even if they are the same. After `if ready { … }`,
  another `if ready { … }` can go the other way.
- `while` and `loop` have no known number of iterations, even if a variable counts them.
- `load_batch(id).await?` continues with what the contract of `load_batch` says about a success. If it is
  just `between(1, 4)`, the compiler does not know that a success means 4. `on_ok` can state it.
- The outcome of a variable is not known if it is `mut`, declared without a value, or part of a tuple. It
  gets lost in `clone()`, `and_then`, `or_else`, `ok`, `err` and `unwrap_or`, and in a `bool` such as
  `let is_ok = result.is_ok();`. Use `match` or `if result.is_ok()` directly, and bind each result with a
  `let` of its own.
- A variable from a pattern needs a new name. In `match result { result => … }`, the outcome of the inner
  `result` is not known, and in `match result { other => … }` it is. After a macro that is a statement and not
  from the standard library, neither is known. Write `Err(error) => Err(error)`, or put the macro into braces.
- `if let Err(Missing) = result { … }` counts as a pattern that might not match, because `Missing` could be
  a constant. If it is a `struct` without fields, use `Err(_)` or `result.is_err()`. A constant whose name
  begins with a lowercase letter, as in `Ok(limit)`, is an error if the pattern decides about effects. Write
  a path such as `self::limit`. It is only accepted in an `if let` without `else` whose body does nothing but
  perform operations, if the contract consists of `at_most` and `unlimited`.
- If an operation returns a reference to a `Result`, that is not its outcome. If effects depend on
  it, or if the contract has `on_ok` or `on_err`, `match entry { … }` for a `&mut` and `entry.is_ok()` for
  any reference are errors. Write `match *entry { … }` and `(*entry).is_ok()`.
- `load().await.is_ok()` does not tell the outcome, but `let result = load().await;` and then
  `result.is_ok()` does.
- An operation whose existence depends on one result, and whose own result is needed later, counts with
  both of its outcomes. So do the effects in a loop, or in a labeled block that a `break` leaves, if they
  depend on a result from before it.
- `on_err` cannot distinguish kinds of errors.
- An effect in a loop that never runs has to be part of the contract, for example with `at_most(0)`,
  if the loop is within another loop.
- A number can only depend on [the lengths of slices](#count-once-for-each-element), and on those of arrays and
  vectors. In `type Ids = Vec<u64>;` and `&&[u64]`, the compiler does not recognize them.
- What a function finds out about a length is lost in [a calculation or a variable that can
  change](#store-what-the-function-finds-out). The same is true for the guards of a `match`, `ids.first().is_some()`,
  a constant in place of a literal, `&` and `|` between conditions, a `match` for a `bool`, and for patterns if the
  parameter is an array and not a slice.
- If the numbers of a contract have no length, as in `at_most(10)`, only `take` limits a loop over a slice.
  If another number of the same contract has one, the compiler compares `at_most(10)` with the length as well. It
  can then reject `take(10)`, because it treats the lengths from 0 to 9 as one.
- If a function compares many lengths with many numbers, there are too many cases. The compiler considers 12 of
  them, and then does without some of the comparisons.
- An array or a vector can have methods of a trait in scope, and those come before the ones of its slice. If one
  of them is called `len` or `first`, the compiler cannot tell which one is meant, which is an error. Pass
  the slice instead.
- In a block that contains an item with an attribute macro, such as another function with `#[effect]`, no name
  counts as a slice or a stored result. The attribute could declare the same name. Move the item out of the
  function.
- Labels with different lifetimes are different effects, even if Rust could use one type as the other. A
  contract cannot contain two labels that differ only in their lifetimes.
- Names that begin with `__efekt_` are reserved in a function with `#[effects]`.

If two services of a function have accessors with the same name, calling that accessor is an error, as
it is without a contract. Choose another name with `#[service(accessor = "...")]`, or use each service
in a function of its own. A third function can require both and await the two.

### Compose with combinators

Effects also have methods that combine them. Without the macros, functions name their environment as
`R` and their output and error in `impl Computation`. Both styles can call each other:

```rust
use efekt::{Computation, Effect};
use pollster::block_on;

#[derive(Debug, PartialEq)]
enum AppError {
    Invalid(String),
    TooLarge(u32),
}

fn parse<R>(text: &str) -> Effect<impl Computation<R, Output = u32, Error = String>> {
    Effect::from_fn(move || text.parse().map_err(|_| text.to_owned()))
}

fn double<R>(value: u32) -> Effect<impl Computation<R, Output = u32, Error = AppError>> {
    Effect::from_async(async move || value.checked_mul(2).ok_or(AppError::TooLarge(value)))
}

fn program<R>(text: &str) -> Effect<impl Computation<R, Output = u32, Error = AppError>> {
    parse(text).map_err(AppError::Invalid).and_then(double)
}

assert_eq!(block_on(program("21").run()), Ok(42));
assert_eq!(block_on(program("x").run()), Err(AppError::Invalid("x".to_owned())));

let recovered = program("x").or_else(|_| Effect::succeed(0));
assert_eq!(block_on(recovered.run()), Ok::<_, AppError>(0));

let failed = Effect::fail(AppError::TooLarge(1));
assert_eq!(block_on(failed.run()), Err::<u32, _>(AppError::TooLarge(1)));
```

| Constructor                       | Computation                                             |
| --------------------------------- | ------------------------------------------------------- |
| `Effect::succeed(value)`          | Succeeds with a value                                   |
| `Effect::fail(error)`             | Fails with a typed error                                |
| `Effect::from_fn(closure)`        | Runs a synchronous closure                              |
| `Effect::from_async(closure)`     | Runs an async closure                                   |
| `Effect::from_env(closure)`       | Runs an async closure that borrows the environment      |

| Method            | Behavior                                                                |
| ----------------- | ----------------------------------------------------------------------- |
| `map`, `map_err`  | Transforms the output or the error                                      |
| `and_then`        | Continues with the effect built from the output                         |
| `or_else`         | Recovers with the effect built from the error                           |
| `zip`             | Runs two effects sequentially and returns both outputs                  |
| `provide(env)`    | Supplies an owned environment, leaving an effect without requirements   |
| `run()`           | Runs an effect without requirements                                     |
| `run_with(env)`   | Runs an effect in an environment, which can be a reference              |

### Substitute services

A test substitutes a service by putting another implementation in the field. Running the program in
a borrowed environment keeps the services, so the test can inspect them afterwards:

```rust
use std::cell::RefCell;

use efekt::{Environment, effect, service};
use pollster::block_on;

#[service]
trait Database {
    async fn find_email(&self, id: u64) -> Result<String, String>;
}

#[service]
trait Mailer {
    async fn send(&self, email: &str) -> Result<(), String>;
}

#[effect]
#[requires(Mailer)]
async fn send(email: &str) -> Result<(), String> {
    env.mailer().send(email).await
}

#[effect]
#[requires(Database, Mailer)]
async fn welcome(id: u64) -> Result<(), String> {
    let email = env.database().find_email(id).await?;
    send(&email).await
}

#[derive(Environment)]
struct App<D, M> {
    #[provides(Database)]
    database: D,
    #[provides(Mailer)]
    mailer: M,
}

struct FixedDatabase;

impl Database for FixedDatabase {
    async fn find_email(&self, id: u64) -> Result<String, String> {
        Ok(format!("user-{id}@example.com"))
    }
}

#[derive(Default)]
struct RecordingMailer(RefCell<Vec<String>>);

impl Mailer for RecordingMailer {
    async fn send(&self, email: &str) -> Result<(), String> {
        self.0.borrow_mut().push(email.to_owned());
        Ok(())
    }
}

let app = App { database: FixedDatabase, mailer: RecordingMailer::default() };
assert_eq!(block_on(welcome(42).run_with(&app)), Ok(()));
assert_eq!(*app.mailer.0.borrow(), ["user-42@example.com"]);

let partial = App { database: (), mailer: RecordingMailer::default() };
assert_eq!(block_on(send("ada@example.com").run_with(&partial)), Ok(()));
```

The last environment is partial. `()` is not a `Database`, so it provides only a `Mailer`. That is
enough for `send`, but `welcome` would not compile with it. Each service depends only on its own
field.

`run_with` accepts an environment, `&env` and `&mut env`. With efekt's `alloc` feature, it also
accepts an `Arc` or `Rc` of an environment.

### What the macros replace

`#[effect]` replaces the signature and the closure of an effect. This is `activate_user` from
[`examples/user-activation`](examples/user-activation) with the macro, and an equivalent without it:

```rust
use efekt::effect;
use user_activation::{ActivationError, User, load_user, save_user, send_welcome};
use user_activation::{Database, HasDatabase, HasMailer, Mailer};

#[effect]
#[requires(Database, Mailer)]
pub async fn activate_user(id: u64) -> Result<User, ActivationError> {
    let mut user = load_user(id).await?;
    if user.active {
        return Err(ActivationError::AlreadyActive(id));
    }
    user.active = true;
    save_user(&user).await?;
    send_welcome(&user).await?;
    Ok(user)
}
```

```rust
use efekt::{Computation, Effect};
use user_activation::{ActivationError, User, load_user, save_user, send_welcome};
use user_activation::{HasDatabase, HasMailer};

pub fn activate_user<R: HasDatabase + HasMailer>(
    id: u64,
) -> Effect<impl Computation<R, Output = User, Error = ActivationError>> {
    Effect::from_env(async move |env: &R| {
        let mut user = load_user(id).run_with(env).await?;
        if user.active {
            return Err(ActivationError::AlreadyActive(id));
        }
        user.active = true;
        save_user(&user).run_with(env).await?;
        send_welcome(&user).run_with(env).await?;
        Ok(user)
    })
}
```

For each service, `#[service]` replaces an accessor trait and its implementations for references.
`#[derive(Environment)]` replaces one implementation per service and environment. Without them, a
`Mailer` needs all of this:

```rust
trait Mailer {}

struct App<D, M> {
    database: D,
    mailer: M,
}

trait HasMailer {
    type Mailer: Mailer;
    fn mailer(&self) -> &Self::Mailer;
}

impl<T: HasMailer> HasMailer for &T {
    type Mailer = T::Mailer;
    fn mailer(&self) -> &T::Mailer {
        T::mailer(self)
    }
}

impl<D, M: Mailer> HasMailer for App<D, M> {
    type Mailer = M;
    fn mailer(&self) -> &M {
        &self.mailer
    }
}
```

In [`examples/user-activation`](examples/user-activation), which has two services and also shares
environments in an `Arc`, the macros replaced 49 lines of accessors and environment with 7.
Its four effectful functions and a helper were 43 lines of signatures and combinators before
`#[effect]`, and are 30 lines with it. `cargo expand` shows the generated code.

### Services from other crates

A service, its implementations and the environment can come from different crates. `#[provides]`
accepts any path to the trait, also through a renamed import. Nothing else needs to be in scope:

```rust
use efekt::Environment;
use user_activation::{InMemoryDatabase, Mailer as Notifications, RecordingMailer, activate_user};

#[derive(Default, Environment)]
struct App {
    #[provides(user_activation::Database)]
    database: InMemoryDatabase,
    #[provides(Notifications)]
    mailer: RecordingMailer,
    retries: u32,
}

assert!(pollster::block_on(activate_user(42).run_with(&App::default())).is_err());
```

`#[requires]` also accepts any path. The methods of the service are then available without an import:

```rust
use efekt::effect;
use user_activation::{ActivationError, User, activate_user};

#[effect]
#[requires(user_activation::Database, user_activation::Mailer)]
async fn reactivate(id: u64) -> Result<User, ActivationError> {
    let user = env.database().find_user(id).await?;
    env.database().save_user(&User { active: false, ..user }).await?;
    activate_user(id).await
}
```

A bare name such as `#[requires(Database)]` needs both `Database` and `HasDatabase` in scope. If you
import a service under another name, import its accessor trait to match: `Mailer as Notifications` and
`HasMailer as HasNotifications`.

The generated code refers to `::efekt`. A crate that renames the dependency, for example to `fx`,
adds `extern crate fx as efekt;` to its root.
[`examples/renamed-dependency`](examples/renamed-dependency) does this.

### Names and supported traits

The names follow from the trait:

| Service          | Requirement         | Accessor            |
| ---------------- | ------------------- | ------------------- |
| `Database`       | `HasDatabase`       | `database()`        |
| `UserRepository` | `HasUserRepository` | `user_repository()` |
| `HttpClient`     | `HasHttpClient`     | `http_client()`     |
| `S3Storage`      | `HasS3Storage`      | `s3_storage()`      |

`#[service(accessor = "db")]` changes only the accessor, here to `db()`.

A service trait can have synchronous, asynchronous, generic and default methods, associated types
and constants, supertraits and `where` clauses. These forms are not supported:

- A service trait cannot be generic. Use associated types.
- An environment must be a struct with named fields.
- A service that extends another service cannot be derived. Implement `efekt::Provides` by hand for
  it, as for services that are not directly in a field.

An effectful function can have generic parameters, `where` clauses, borrowed arguments, patterns,
attributes and conditional parameters. It returns a `Result`, or an alias of one such as
`io::Result<A>`. These forms are not supported:

- Methods with a receiver, and functions that are `const`, `extern` or not `async`.
- `#[requires]` above `#[effect]`.

`#[cfg_attr(feature = "audit", requires(Audit))]` states a conditional requirement.

### Missing services

[`examples/user-activation`](examples/user-activation) is a complete workflow in its own crate. Run
it with `cargo run -p user-activation`. Leaving out its mailer does not compile:

```rust,compile_fail
use user_activation::{Env, InMemoryDatabase, activate_user};

let env = Env { database: InMemoryDatabase::default(), mailer: () };
let result = pollster::block_on(activate_user(42).provide(env).run());
```

```text
error[E0277]: the trait bound `Env<InMemoryDatabase, ()>: HasMailer` is not satisfied
  = note: an environment provides `Mailer` through a `#[provides(Mailer)]` field whose type implements `Mailer`
note: required by a bound in `activate_user`
  | #[requires(Database, Mailer)]
  |                      ^^^^^^ required by this bound in `activate_user`
```

A function must also list the services of the effects that it awaits, wherever they are defined:

```rust,compile_fail
use efekt::effect;
use user_activation::{ActivationError, User, activate_user};

#[effect]
#[requires(user_activation::Database)]
async fn activate_quietly(id: u64) -> Result<User, ActivationError> {
    activate_user(id).await
}
```

```text
error[E0277]: the trait bound `&__Env: HasMailer` is not satisfied
  |     activate_user(id).await
  |     ^^^^^^^^^^^^^^^^^ the trait `HasMailer` is not implemented for `&__Env`
  = note: a function with `#[effect]` that uses `Mailer`, directly or through another effect, needs `#[requires(Mailer)]`
```

### Spawn on a multithreaded executor

The future of a program is `Send` whenever its parts are, also when it is composed from functions in
several crates. `tokio::spawn` then accepts it:

```rust
use std::sync::Arc;

use tokio::runtime::Runtime;
use user_activation::{Env, InMemoryDatabase, RecordingMailer, activate_user};

let env = || Env { database: InMemoryDatabase::default(), mailer: RecordingMailer::default() };
let shared = Arc::new(env());

Runtime::new().unwrap().block_on(async {
    let owned = tokio::spawn(activate_user(42).provide(env()).run());
    let shared = tokio::spawn(activate_user(42).run_with(Arc::clone(&shared)));

    assert!(owned.await.unwrap().is_err());
    assert!(shared.await.unwrap().is_err());
});
```

Three separate properties decide what you can do with a program:

| Property  | Needed to                                 | A program has it if                              |
| --------- | ----------------------------------------- | ------------------------------------------------ |
| `Send`    | Move between threads                      | The environment, all captures and everything held across an `.await` are `Send` |
| `Sync`    | Lend the environment to `Send` programs   | Concerns only the environment, which `Effect::from_env` borrows across an `.await` |
| `'static` | Outlive the caller, as in `tokio::spawn`  | It borrows nothing local                         |

`activate_user(42).run_with(&env)` is `Send` but not `'static`: it can be awaited inside a `Send`
task, but not spawned. To spawn it, give the program its environment with `provide(env)`, share one
in an `Arc`, or move `env` into an `async` block that lends it. An environment never needs to be
`Clone`, and `Arc` is optional. It needs efekt's `alloc` feature.

### Write services for `Send` programs

By default, a service promises nothing about `Send`. The compiler checks it where the environment's
type is known, so the same trait accepts shareable and local implementations.

Code that is generic over the environment cannot see the implementation. To spawn there, declare the
service with `#[service(send)]`, which excludes local implementations:

```rust
use efekt::{effect, service};
use tokio::task::JoinHandle;

#[service(send)]
trait Clock {
    async fn now(&self) -> u64;
}

struct FixedClock;

impl Clock for FixedClock {
    async fn now(&self) -> u64 {
        7
    }
}

#[effect]
#[requires(Clock)]
async fn now() -> Result<u64, String> {
    Ok(env.clock().now().await)
}

fn spawn_now<R: HasClock + Send + Sync + 'static>(env: R) -> JoinHandle<Result<u64, String>> {
    tokio::spawn(now().run_with(env))
}
```

The bounds on `R` are not enough on their own: that an environment is `Send + Sync` says nothing
about the futures that its services return. `#[service(send)]` adds that promise to every
`async fn`. It also makes `Sync` a supertrait, because a future that borrows the service is `Send`
only if the service is `Sync`. Synchronous methods do not change, and nothing has to be `'static`.

Default methods can need more than `Sync`. Whoever holds a mutable reference can move the service
out of it, so a future that uses `&mut self` is `Send` only if the service itself is. Declare that on
the method:

```rust
use efekt::service;

#[service(send)]
trait Counter {
    fn value(&self) -> u64;

    fn set(&mut self, value: u64);

    async fn is_zero(&self) -> bool {
        self.value() == 0
    }

    async fn reset(&mut self)
    where
        Self: Send,
    {
        self.set(0);
    }
}
```

A service that is `Sync` but not `Send` can still implement `Counter` and use `is_zero`. With
`trait Counter: Send` it could not.

| Receiver of a default `async fn` | `Self: Send` |
| --- | --- |
| `&self`, `Pin<&Self>` | Not needed. `Sync` is enough. |
| `self`, `Arc<Self>` | Added by the macro, because the future always owns the receiver. |
| `&mut self`, `Pin<&mut Self>` | Declare it if the body uses the receiver, even only to read. |

The macro does not add the last one for you. Only the compiler knows what the body captures, and a
bound on every such method would exclude services that work without it. If you forget the bound, the
compiler shows where to add it.

### Run local effects

Effects can use `Rc`, `RefCell` and other values that are not `Send`. They run on any executor that
does not require it, such as `block_on` or Tokio's `LocalSet`:

```rust
use std::rc::Rc;

use efekt::Effect;

let program = Effect::succeed(Rc::new(42)).map(|value| *value + 1);

assert_eq!(pollster::block_on(program.run()), Ok::<_, String>(43));
```

Spawning such a program on a multithreaded executor does not compile, and the error names the value
that is not `Send`.

## Design

In `Effect<C>`, `C` is a `Computation<R>`: a state machine that owns an environment `R` and produces
`Result<Output, Error>`. Functions name it as `impl Computation<R, Output = A, Error = E>`, which
corresponds to `Effect<A, E, R>`.

- **Plans.** An effect does not contain its computation, but only the plan for it: what the effect
  captures. `run_with` builds the computation from the plan and the environment. An effect that is
  passed to another one therefore takes the space of its captures there, and not that of its whole
  execution.

- **Laziness.** Constructing, composing and providing an effect only moves values. Nothing executes
  until the future returned by `run` or `run_with` is polled. Both consume the effect, and `Effect`
  is not `Clone`, so it cannot run twice.
- **Requirements.** `R` stays generic until the environment is supplied. Combinators require both
  effects to use the same `R`, so a function must declare every bound that its parts need. `run`
  uses `()`, which supplies no service.
- **Services.** `#[service] trait Database` generates a key type, `DatabaseKey`, and records it in a
  supertrait of `Database` that every type implements. `#[provides(path)]` reads the key from the
  trait at that path and implements `Provides<DatabaseKey>` for the environment. `HasDatabase` is
  implemented for everything that implements `Provides<DatabaseKey>`. The derive therefore never
  guesses the name of an accessor, and efekt itself forwards `Provides` through references.
- **Effectful functions.** `#[effect]` moves the body of a function into a future that owns the
  environment, and adds a type parameter for it. `#[requires(Database)]` becomes the bound
  `HasDatabase`. For `load_user` above, it generates this, shortened:

  ```rust,ignore
  pub fn load_user<__Env>(
      id: u64,
  ) -> Effect<impl Computation<__Env, Output = User, Error = DatabaseError, Plan = impl Sized>>
  where
      __Env: HasDatabase,
  {
      suspended(move |environment: __Env, _| async move {
          let result: Result<User, DatabaseError> = {
              let env = &environment;
              let id = id;
              Perform::perform(env.database().find_user(id), &environment).await
          };
          (environment, result)
      })
  }
  ```

  In a longer body, `return` and `?` leave the block instead of the function. If the body invokes a
  macro that might contain a `return`, it stays in an `async` block of its own, which costs a few
  bytes and one more level of nesting.

- **Awaiting.** `Perform` is a hidden trait with one implementation for effects and one for
  everything that is a future. No type is both, so the choice is never ambiguous, and an operation
  with an unmet requirement does not compile. The macro does not guess from names or signatures.
- **Grades.** Every effect has an associated type `Grade`, next to its plan. For a function with
  `#[effects]`, it is the contract. A signature that does not mention it makes it opaque, so unknown
  effects need no special case: no rule applies to them. `#[effect]` records the type of each awaited
  operation in a zero-sized slot, and describes the control flow of the body as function calls:

  ```rust,ignore
  graded(move |environment: __Env, contract| async move {
      type Contract = (Occurs<Read, Between<Times<1>, Times<2>>>, ());
      let (slot0, (slot1, ())) = link::<Contract, (_, (_, ()))>(contract);
      let result = {
          let env = <__Env as HasDatabase>::track(&environment, ());
          let first = recorded(load_user(first), &environment, slot0).await?;
          let second = recorded(load_user(second), &environment, slot1).await?;
          Ok((first, second))
      };
      if false {
          let _ = impossible();
          let state = begin(contract);
          let state = spend(state, slot0);
          can_end(state);
          let state = spend(state, slot1);
          can_end(state);
          can_end(state);
      }
      (environment, result)
  })
  ```

  The type of `contract` is the grade in the signature. So a lifetime that the contract leaves out, as in
  `Lent<'_>`, is the same one for the body as for the callers.

  A state is a type with the least and the greatest number of occurrences of each label. The trait
  solver computes the next one, so mistakes are type errors and the calls never have to run. They do
  not exist in the compiled program, not even in debug builds. The macro rejects every expression
  whose control flow it does not know. The documentation of `efekt::grade` lists the rules.
- **`Send`.** Each combinator is a struct that contains the effects it combines, and the future
  contains the whole program. The compiler therefore infers `Send` from the parts, even behind
  `impl Computation`. No API requires it.
- **Environment.** The future owns the environment and passes it to one effect at a time. Composition
  never clones it.
- **Inference.** `Effect::succeed` leaves its error type open and `Effect::fail` its output type,
  as `Ok` and `Err` do. If nothing else determines them, they need an annotation.

### Trade-offs

- **The environment is supplied all at once.** Calling `.provide(database).provide(mailer)` in any
  order is possible, but each function would need an extra type parameter per service, and a
  partially provided program would not be an effect. A generic environment such as `App` above gives
  the same checks.
- **`HasDatabase` cannot be implemented by hand.** Implement `Provides<DatabaseKey>` instead, which
  also covers references to the environment.
- **Outputs cannot borrow from the environment.** They can borrow from anything else.
- **Branches need one type.** Two functions that return effects return different types, even if
  their signatures match. To choose between them, await them in an effectful function.
- **Requirements are written down.** The macro sees one function at a time, so it cannot collect the
  services of the effects that a function awaits. The compiler reports the ones that are missing.
- **Contracts are types instead of constants.** Checking them with associated constants would be
  simpler and give shorter messages. But the compiler evaluates such constants only when it compiles
  a caller with concrete types. A wrong contract in a generic library function would pass
  `cargo check`, and fail in somebody else's crate.
- **A contract is written down, not inferred.** The compiler could derive the grade of a body, but
  then a change in one function would change the types of all its callers, and an error would appear
  far from its cause.
- **Labels are found by position.** Stable Rust cannot express that two types differ. The compiler
  therefore infers at which position of the contract a label is. If it is at two positions, because of
  an alias, it reports an ambiguity.
- **An effect that calls itself names its environment.** Each nested effect borrows the environment of
  the one that runs it, so a recursive function would need endlessly many reference types. With
  `#[effect(env = "env: R")]` and `R: Copy`, it can call itself with `run_with(*env)` in a `Box`.
- **A handwritten signature hides whether the plan is `Send`.** The compiler sees through
  `impl Computation`, but not to the plan behind it. This matters only if an effect has to be `Send`
  before it runs. Then add `Plan = impl Sized`, as `#[effect]` does:

  ```rust
  use efekt::{Computation, Effect};

  fn answer<R>() -> Effect<impl Computation<R, Output = u32, Error = String, Plan = impl Sized>> {
      Effect::succeed(42)
  }

  let program = answer();
  let thread = std::thread::spawn(|| pollster::block_on(program.run()));
  assert_eq!(thread.join().unwrap(), Ok(42));
  ```

- **Very deep programs need a higher recursion limit.** By default, effectful functions can await each
  other about 19 levels deep, functions with `Effect::from_env` 11 levels, and about 60 combinators
  can follow each other. Plain async functions reach 40 levels. The compiler limits how deeply types
  contain each other, and a level of effects counts about twice as much as one of async functions.
  `#![recursion_limit = "256"]` doubles all of these.
- **`pin-project-lite` is a dependency.** Polling nested state machines requires pin projections,
  which stable Rust cannot express in safe code. The macro generates them, and efekt itself forbids
  `unsafe`. Combinators built only from closures and `async` blocks avoid the dependency, but their
  compile time grows exponentially with nesting.

### Performance

All numbers are from x86-64 and Rust 1.101. They depend on the program and the machine, so measure
your own with the examples at the end of this section.

**Memory.** A program of effects is one future. It contains each environment once, reuses the space of
steps that have finished, and allocates nothing. Functions with `#[effect]` take the same space as
`async fn`s that receive the environment as a reference:

| Function                                | `async fn` | `Effect::from_env` | `#[effect]` |
| --------------------------------------- | ---------- | ------------------ | ----------- |
| `load`, which uses one service          | 56 bytes   | 80 bytes           | 56 bytes    |
| `update`, which awaits `load`           | 88 bytes   | 136 bytes          | 88 bytes    |
| `update_all`, which awaits it in a loop | 144 bytes  | 224 bytes          | 136 bytes   |
| `update_later`, which keeps the result  | 112 bytes  | 152 bytes          | 112 bytes   |

An effect that has not started takes the space of its captures. Effects that are passed to effects
therefore grow by 16 bytes per level here. An `async fn` that receives a future reserves space for it
twice, as an argument and while it runs, so it doubles. The last column is efekt before plans:

| Wrappers | Effect   | Future    | `or_else` | `async fn`    | Future without plans |
| -------- | -------- | --------- | --------- | ------------- | -------------------- |
| 0        | 16 bytes | 48 bytes  | 48 bytes  | 48 bytes      | 80 bytes             |
| 4        | 16 bytes | 112 bytes | 80 bytes  | 888 bytes     | 7760 bytes           |
| 8        | 16 bytes | 176 bytes | 112 bytes | 14,328 bytes  | 629,840 bytes        |
| 12       | 16 bytes | 240 bytes | 144 bytes | 229,368 bytes | 51,018,320 bytes     |

Ten wrappers run on a stack of 16 KiB, also in debug builds. Before, they needed 4 MiB in release
builds and 32 MiB in debug builds.

An owned environment is part of the future, and moves with it. Three steps with an environment of
4096 bytes take 4136 bytes, and 48 with a reference to it.

A contract adds no data to an effect that has not started. A function with one that calls services
keeps a reference to each of them in its future, instead of one to the environment. Each function in
the first table takes 8 more bytes with a contract, and so does a chain of 12 functions as a whole. A
function that receives an effect as an argument needs 8 more bytes per level. `on_ok` and `on_err` make
no difference: the size and the machine code are the same as with a flat contract.

**Speed.** Nanoseconds for a whole program, whose innermost calls are ready at once or suspend three
times:

| Program                    | Ready: `async fn` | Ready: effects | Suspending: `async fn` | Suspending: effects |
| -------------------------- | ----------------- | -------------- | ---------------------- | ------------------- |
| 10 nested `#[effect]`s     | 20                | 12             | 28                     | 35                  |
| 10 nested `from_env`s      | 20                | 26             | 28                     | 71                  |
| 10 steps with `and_then`   | 40                | 46             | 158                    | 232                 |
| 6 wrappers                 | 79                | 18             | 87                     | 30                  |

A contract makes a difference of about 10% in either direction, because the optimizer sees slightly
different code.

A resumed future polls every level above the one that waits. For effects, that is up to two functions
per level. The optimizer decides how much of it remains.

**Compile time.** Milliseconds for a small program with functions that await each other, including
Cargo. Dependencies are already compiled:

| Levels               | 4   | 12  | 20  | 40  |
| -------------------- | --- | --- | --- | --- |
| `async fn`, debug    | 98  | 110 | 123 | 158 |
| `#[effect]`, debug   | 112 | 155 | 198 | 297 |
| `async fn`, release  | 97  | 116 | 146 | 275 |
| `#[effect]`, release | 113 | 178 | 272 | 691 |

Without contracts, efekt compiles as fast as before it had them. With contracts, the compiler has more
to do:

| Levels                        | 4   | 12  | 20  | 40  |
| ----------------------------- | --- | --- | --- | --- |
| `async fn`, check             | 49  | 56  | 60  | 83  |
| `#[effect]`, check            | 55  | 77  | 102 | 170 |
| `#[effects]`, check           | 61  | 94  | 128 | 225 |
| `on_ok` and `on_err`, check   | 67  | 108 | 147 | 260 |
| `#[effects]`, debug           | 120 | 174 | 221 | 358 |
| `on_ok` and `on_err`, debug   | 126 | 184 | 237 | 396 |
| `#[effects]`, release         | 123 | 201 | 304 | 758 |
| `on_ok` and `on_err`, release | 131 | 213 | 327 | 800 |

That is one to two more milliseconds per function and `.await`, and two to three with both groups. The
time grows just as evenly with the number of `?` and of branches in a single function. Contracts do not
change how deeply functions can await each other.

An operation costs four to five milliseconds instead of two if its result stays in a variable while others
follow. A function that keeps 40 results until its end takes 232 milliseconds to check. There is no limit on
their number. The [effect checker](docs/effect-checker.md#what-it-costs) explains what these times consist of.

A function that uses the value of a macro, such as `format!`, takes three to four milliseconds longer, because the
compiler checks the contract on a second copy of the body. The same goes for a macro that is a statement and not
from the standard library, if the contract relies on a variable from before it. Other macros cost nothing.

The number of iterations does not matter: `cargo check` takes between 51 and 62 milliseconds for a loop
with 1 iteration, with 1,000,000 and with 1,000,000,000. Nested loops matter if each of them has a
`break`, a `continue` and a `?`, because the compiler has to describe the inner ones for each outer one:

| Nested loops                 | 1   | 2   | 4   | 8   |
| ---------------------------- | --- | --- | --- | --- |
| Operations only, check       | 50  | 56  | 65  | 87  |
| With jumps, check            | 57  | 72  | 113 | 273 |
| Operations only, release     | 103 | 111 | 121 | 165 |
| With jumps, release          | 120 | 137 | 209 | 486 |

A contract with loops needs up to 21 MB more memory for the compiler here, and nothing at run time.

Effects that are passed to effects take 145 milliseconds for 12 levels in a release build, but a second
in a debug build. Above ten levels, each further one takes several times longer there, because of full
debug information. The compiler checks whether a struct contains itself with ever larger type
parameters, and compares those without remembering what it has seen. A closure that captures a generic
argument and returns a future mentions the type of that argument four times.

If you nest that many, reduce the debug information. Backtraces keep their line numbers:

```toml
[profile.dev]
debug = "line-tables-only"
```

<details>
<summary>The same behaviour without efekt</summary>

```rust,no_run
use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll};

struct Later<F>(F);

struct Running<X>(Pin<Box<X>>);

impl<X: Future> Future for Running<X> {
    type Output = X::Output;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<X::Output> {
        self.0.as_mut().poll(cx)
    }
}

trait Start {
    type Future: Future<Output = u32>;

    fn start(self) -> Self::Future;
}

impl<X: Future<Output = u32>, F: FnOnce() -> X> Start for F {
    type Future = X;

    fn start(self) -> X {
        self()
    }
}

fn wrap<S: Start>(inner: Later<S>) -> Later<impl Start> {
    Later(move || async move { Running(Box::pin(inner.0.start())).await + 1 })
}

// With full debug information, fourteen levels take a second longer to compile than three, and each
// further one takes about four times as long.
let program = wrap(wrap(wrap(Later(|| async { 0 }))));
drop(program.0.start());
```

</details>

**Recommendations** for code that has to be small or fast:

- Lend the environment with `run_with(&app)`, or provide an `Arc`. Provide an owned environment if it is
  small, or if the future has to own everything.
- Prefer `#[effect]` to `Effect::from_env`, which needs a second future to lend the environment to a
  closure. Prefer either to long chains of combinators.
- Pass effects to effects freely. For a single transformation, `map` and `or_else` are smaller.
- Do not hold large values across an `.await`, as in any `async fn`. Arguments count, because they
  live until the function ends.
- In an effectful function, avoid macros other than the standard ones above if the function is nested
  deeply. They keep the body in a future of its own.

These commands print the numbers of this section. The last two take a few minutes, and accept
`--efekt PATH` to measure another checkout of `crates/efekt`. `verification_cost` measures
[what contracts cost](docs/effect-checker.md#what-a-contract-costs):

```sh
cargo run --release -p efekt --example future_size
cargo run --release -p efekt --example scaling
cargo run --release -p efekt --example compile_scaling -- check debug release incremental
cargo run --release -p efekt --example verification_cost -- check incremental
```

`cargo test -p efekt --test representation` checks the growth of futures and the use of the stack.

### Planned

None of this exists yet:

- Counts that depend on more than the lengths of slices: other collections and iterators, products of
  lengths, and conditions on the arguments.
- Optional verification of such counts with Verus.
  [The checker](docs/effect-checker.md#what-verus-could-prove) has a list of what it could prove. It could
  also check what is trusted today: that the implementations of a service do what `#[emits]` says.

All have to respect what makes the numbers above possible. A grade is an associated type. It adds no
data to a plan or a computation, no future around an effect, and no type that names the effect it
belongs to more than once.

## Setup

Nix provides the tools, Cargo manages the workspace, and Verus is needed only to check proofs.

You need Git, [Nix](https://nixos.org/download/) with flakes enabled,
[direnv](https://direnv.net/) and [nix-direnv](https://github.com/nix-community/nix-direnv). You do
not need rustup.

On NixOS, this configures everything except Git:

```nix
{
  nix.settings.experimental-features = [ "nix-command" "flakes" ];
  programs.direnv.enable = true;
}
```

On other systems:

1. Add `experimental-features = nix-command flakes` to `~/.config/nix/nix.conf`.
2. Run `nix profile install nixpkgs#direnv nixpkgs#nix-direnv`.
3. Add `source $HOME/.nix-profile/share/nix-direnv/direnvrc` to `~/.config/direnv/direnvrc`.
4. [Hook direnv into your shell](https://direnv.net/docs/hook.html).

Then, from the repository root:

```sh
direnv allow
cargo test --workspace
```

## Environments

| Environment    | Contents                                         | Enter manually               |
| -------------- | ------------------------------------------------ | ---------------------------- |
| `default`      | Rust toolchain, Cargo tools and Nix linters      | `nix develop`                |
| `verification` | Everything in `default`, plus Verus and its Z3   | `nix develop .#verification` |

direnv picks the environment from the directory you are in:

- The repository root uses `default`.
- `verification/` uses `verification`. Run `direnv allow` there once.

To use the verification environment everywhere, change the root `.envrc` to
`use flake .#verification`, run `direnv allow` again, and leave that change uncommitted.

## Cargo commands

```sh
cargo check --workspace
cargo build --workspace
cargo test --workspace
cargo nextest run --workspace
cargo test --doc --workspace
cargo clippy --workspace --all-targets
cargo fmt --all
cargo expand -p user-activation --lib services
cargo llvm-cov
cargo deny check
cargo hack check --feature-powerset
```

`nix flake check` runs the Nix linters, the formatting, Clippy and test checks, and the Verus smoke
test. It downloads the Verus toolchain the first time. `nix fmt` formats the Nix files.

`cargo test` also generates thousands of effectful programs and compares what the compiler says about
their contracts with what they do. After a change of the effect checker, try more of them:

```sh
EFEKT_TESTING_PROFILE=extended cargo test -p efekt-testing
```

[`docs/property-testing.md`](docs/property-testing.md) explains these tests, and
[`docs/effect-checker.md`](docs/effect-checker.md) the checker.

## Verification

`verification/smoke-test` is a separate Cargo workspace with its own lockfile, so neither Verus nor
its `vstd` library enters the dependency graph of the main crates. In the verification environment:

```sh
cd verification/smoke-test
cargo verus verify
```

The first run also verifies `vstd`, which takes 30 seconds or more. `cargo verus focus` skips
dependencies.

The `invalid-postcondition` feature adds a function with a false postcondition. This command must
fail with `postcondition not satisfied`:

```sh
cargo verus focus --features invalid-postcondition
```

To verify another crate, depend on the same `vstd` version and add this to its `Cargo.toml`:

```toml
[package.metadata.verus]
verify = true
```

Verus requires its own Rust version. The `verus` and `cargo verus` commands use that compiler
internally, while `rustc` and every other Cargo command keep using the version in
`rust-toolchain.toml`.

## Updating

### Rust

1. Set `channel` in `rust-toolchain.toml` to the new stable release.
2. Run `nix flake update rust-overlay` if the locked overlay does not know that release yet.
3. Run `TRYBUILD=overwrite cargo test --workspace --test compile` and review the changes to the
   expected compiler errors in `tests/ui`.
4. Run `nix flake check`.

### Verus

1. Choose a stable (not rolling) [release](https://github.com/verus-lang/verus/releases).
2. In `nix/verus.nix`, set `version` and copy the three `sha256:` digests from the release page.
3. Set `rustVersion` to the channel in that release's `rust-toolchain.toml`. The build fails if they
   differ.
4. In `verification/smoke-test/Cargo.toml`, set `vstd` to the version that
   `cargo verus toolchain list` prints for the release.
5. Run `cargo verus verify` in `verification/smoke-test` to update its lockfile.
6. Run `nix flake check`, which also confirms that Verus and `vstd` match.

Keep `rust-version` in the root `Cargo.toml` no newer than the Verus compiler, so that Verus can
build the workspace.

### Other tools

Run `nix flake update nixpkgs`.

## Platform notes

- `x86_64-linux` is tested. `aarch64-linux` and `aarch64-darwin` are configured, but have only been
  evaluated, not built or run.
- Intel Macs are not supported, because nixpkgs no longer supports `x86_64-darwin`.
- Verus comes from the official release binaries, because nixpkgs does not package it and its Z3
  is a version that Verus does not accept.
- `cargo verus fmt` does not work, because `verusfmt` is not included. `cargo fmt` works but leaves
  code inside `verus!` unformatted.
- `cargo flamegraph` on Linux needs `kernel.perf_event_paranoid` to be `2` or lower.
- `cargo deny check` downloads the RustSec advisory database, so it is not part of
  `nix flake check`.
