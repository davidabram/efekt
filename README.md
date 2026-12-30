# efekt

An experimental effect system for Rust, inspired by Effect TS, ZIO and Granule, with optional
formal verification through [Verus](https://github.com/verus-lang/verus).

An effect is a lazy, asynchronous computation whose type states its output, its typed error and the
services it needs. The compiler rejects a program that runs an effect without those services. efekt
uses stable Rust, static dispatch and native `async`/`await`. It is `no_std`, does not allocate and
works with any executor, multithreaded or local.

Quantitative effect tracking and formal verification are [planned](#planned), not implemented.
`#[requires]` states which services a function uses, but not how often.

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
futures could no longer be spawned. Macros also need `run_with(env)`, except for standard ones that
evaluate their arguments in place, such as `vec!`, `println!` and `assert_eq!`. If you forget it, the
program does not compile, because an effect is not a future.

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

`Effect<C>` contains a `Computation<R>`: a state machine that is polled with an environment `R` and
produces `Result<Output, Error>`. Functions name it as
`impl Computation<R, Output = A, Error = E>`, which corresponds to `Effect<A, E, R>`.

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
- **Effectful functions.** `#[effect]` moves the body of a function into the async closure of
  `Effect::from_env` and adds a type parameter for the environment. `#[requires(Database)]` becomes
  the bound `HasDatabase`. For `load_user` above, it generates this, shortened:

  ```rust,ignore
  pub fn load_user<__Env>(
      id: u64,
  ) -> Effect<impl Computation<__Env, Output = User, Error = DatabaseError>>
  where
      __Env: HasDatabase,
  {
      Effect::from_env(async move |environment: &__Env| -> Result<User, DatabaseError> {
          let env = environment;
          let id = id;
          Perform::perform(env.database().find_user(id), environment).await
      })
  }
  ```

- **Awaiting.** `Perform` is a hidden trait with one implementation for effects and one for
  everything that is a future. No type is both, so the choice is never ambiguous, and an operation
  with an unmet requirement does not compile. The macro does not guess from names or signatures.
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
- **An effect that calls itself names its environment.** Each nested effect borrows the environment of
  the one that runs it, so a recursive function would need endlessly many reference types. With
  `#[effect(env = "env: R")]` and `R: Copy`, it can call itself with `run_with(*env)` in a `Box`.
- **An effect reserves space for its execution.** It is about as large as its future, and it is only
  `Send` if its future is.
- **Very deep programs need a higher recursion limit.** By default, simple effectful functions can
  await each other about 13 levels deep, and about 50 combinators can follow each other. Plain async
  functions reach about 40 levels. `#![recursion_limit = "256"]` doubles this.
- **`pin-project-lite` is a dependency.** Polling nested state machines requires pin projections,
  which stable Rust cannot express in safe code. The macro generates them, and efekt itself forbids
  `unsafe`. Combinators built only from closures and `async` blocks avoid the dependency, but their
  compile time grows exponentially with nesting.

### Overhead

Combinators reuse the space of the effects that have finished, and do not copy captures:

| Program with a 64-byte capture            | Future    | Effect    |
| ----------------------------------------- | --------- | --------- |
| Handwritten `async fn` with three steps   | 160 bytes |           |
| One effect                                | 134 bytes | 133 bytes |
| With one `and_then`                       | 144 bytes | 136 bytes |
| With two `and_then`s                      | 152 bytes | 144 bytes |

`cargo run --release -p efekt --example future_size` prints these sizes, here for x86-64 and Rust
1.101. They depend on the program, so they do not show that efekt is always as small as handwritten
code.

Functions that await each other cost more than plain async functions, because each effect owns or
borrows its environment separately. This compares three functions that call each other:

| Function                          | `async fn` | `Effect::from_env` | `#[effect]` |
| --------------------------------- | ---------- | ------------------ | ----------- |
| `load`, which uses one service    | 56 bytes   | 96 bytes           | 96 bytes    |
| `update`, which awaits `load`     | 88 bytes   | 168 bytes          | 176 bytes   |
| `update_all`, which awaits it in a loop | 144 bytes | 272 bytes      | 280 bytes   |

`#[effect]` can take 8 bytes more than the handwritten form, for a second reference to the
environment. The size grows by the same amount with every level. Large arguments are stored up to
three times while a function runs. An array of 1024 bytes takes 3112 bytes, compared with 2050 in an
`async fn`.

In a benchmark of ten nested calls that are ready at once, a call took about 4 nanoseconds longer than
in plain async functions, with and without the macros. Nothing is allocated and no environment is
cloned.

Compile time grows about linearly for functions that await each other. 40 of them took 0.4 seconds to
compile, compared with 0.2 seconds for plain async functions. Effects that are passed to effects are
an exception: seven that wrap each other took 2 seconds, and each further one takes several times
longer.

The accessors of services and environments compile to the same instructions as handwritten ones.

### Planned

None of this exists yet:

- Quantitative effect grades, which would limit how often an effect uses a service.
- Optional verification of those grades with Verus.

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
