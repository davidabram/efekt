# efekt

An experimental effect system for Rust, inspired by Effect TS, ZIO and Granule, with optional
formal verification through [Verus](https://github.com/verus-lang/verus).

An effect is a lazy, asynchronous computation whose type states its output, its typed error and the
services it needs. The compiler rejects a program that runs an effect without those services. efekt
uses stable Rust, static dispatch and native `async`/`await`. It is `no_std`, does not allocate and
works with any executor, multithreaded or local.

Quantitative effect tracking, procedural macros and formal verification are [planned](#planned), not
implemented.

## Usage

The crates are not published. The examples below are compiled and run by `cargo test --doc`, with
[pollster](https://docs.rs/pollster) as the executor.

### Create, fail and compose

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

### Require, provide and substitute services

A service is an ordinary trait. For each service, an accessor trait such as `HasMailer` says that an
environment supplies it. Implementing it for `&T` lets effects run in a borrowed environment. An
effect declares what it needs as bounds on `R`:

```rust
use std::cell::RefCell;

use efekt::{Computation, Effect};
use pollster::block_on;

trait Database {
    async fn find_email(&self, id: u64) -> Result<String, String>;
}

trait Mailer {
    async fn send(&self, email: &str) -> Result<(), String>;
}

trait HasDatabase {
    type Database: Database;
    fn database(&self) -> &Self::Database;
}

trait HasMailer {
    type Mailer: Mailer;
    fn mailer(&self) -> &Self::Mailer;
}

impl<T: HasDatabase> HasDatabase for &T {
    type Database = T::Database;
    fn database(&self) -> &T::Database {
        T::database(self)
    }
}

impl<T: HasMailer> HasMailer for &T {
    type Mailer = T::Mailer;
    fn mailer(&self) -> &T::Mailer {
        T::mailer(self)
    }
}

fn find_email<R: HasDatabase>(id: u64) -> Effect<impl Computation<R, Output = String, Error = String>> {
    Effect::from_env(async move |env: &R| env.database().find_email(id).await)
}

fn send<R: HasMailer>(email: String) -> Effect<impl Computation<R, Output = (), Error = String>> {
    Effect::from_env(async move |env: &R| env.mailer().send(&email).await)
}

fn welcome<R: HasDatabase + HasMailer>(id: u64) -> Effect<impl Computation<R, Output = (), Error = String>> {
    find_email(id).and_then(send)
}

struct Env<D, M> {
    database: D,
    mailer: M,
}

impl<D: Database, M> HasDatabase for Env<D, M> {
    type Database = D;
    fn database(&self) -> &D {
        &self.database
    }
}

impl<D, M: Mailer> HasMailer for Env<D, M> {
    type Mailer = M;
    fn mailer(&self) -> &M {
        &self.mailer
    }
}

struct FixedDatabase;

impl Database for FixedDatabase {
    async fn find_email(&self, id: u64) -> Result<String, String> {
        Ok(format!("user-{id}@example.com"))
    }
}

struct ConsoleMailer;

impl Mailer for ConsoleMailer {
    async fn send(&self, email: &str) -> Result<(), String> {
        println!("to {email}: welcome!");
        Ok(())
    }
}

let program = welcome(42).provide(Env { database: FixedDatabase, mailer: ConsoleMailer });
assert_eq!(block_on(program.run()), Ok(()));

#[derive(Default)]
struct RecordingMailer(RefCell<Vec<String>>);

impl Mailer for RecordingMailer {
    async fn send(&self, email: &str) -> Result<(), String> {
        self.0.borrow_mut().push(email.to_owned());
        Ok(())
    }
}

let env = Env { database: FixedDatabase, mailer: RecordingMailer::default() };
assert_eq!(block_on(welcome(42).run_with(&env)), Ok(()));
assert_eq!(*env.mailer.0.borrow(), ["user-42@example.com"]);
```

### Missing services

[`examples/user-activation`](examples/user-activation) is a complete workflow in its own crate. Run
it with `cargo run -p user-activation`. Leaving out its mailer does not compile:

```rust,compile_fail
use user_activation::{Env, InMemoryDatabase, activate_user};

let env = Env { database: InMemoryDatabase::default(), mailer: () };
let result = pollster::block_on(activate_user(42).provide(env).run());
```

```text
error[E0277]: the trait bound `(): user_activation::Mailer` is not satisfied
  = note: required for `Env<InMemoryDatabase, ()>` to implement `HasMailer`
note: required by a bound in `activate_user`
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
`Clone`, and `Arc` is optional. To use one, implement the accessor traits for `Arc<T>` as for `&T`.

### Write services for `Send` programs

A service trait can use a plain `async fn`. The compiler checks `Send` where the environment's type
is known, so the same trait accepts shareable and local implementations.

Code that is generic over the environment cannot see the implementation. To spawn there, the trait
must promise `Send`, which excludes local implementations:

```rust
use efekt::{Computation, Effect};
use tokio::task::JoinHandle;

trait Clock: Send + Sync {
    fn now(&self) -> impl Future<Output = u64> + Send;
}

trait HasClock {
    type Clock: Clock;
    fn clock(&self) -> &Self::Clock;
}

fn now<R: HasClock>() -> Effect<impl Computation<R, Output = u64, Error = String>> {
    Effect::from_env(async |env: &R| Ok(env.clock().now().await))
}

fn spawn_now<R: HasClock + Send + Sync + 'static>(env: R) -> JoinHandle<Result<u64, String>> {
    tokio::spawn(now().run_with(env))
}
```

Implementations can still write `async fn now(&self) -> u64`. `Send + Sync` on an environment or
service says nothing about the futures that its methods return.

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
  partially provided program would not be an effect. A generic environment such as `Env` above gives
  the same checks.
- **Accessor traits are boilerplate.** Each service needs one, plus an implementation for each
  environment type and for each kind of reference to it.
- **Outputs cannot borrow from the environment.** They can borrow from anything else.
- **Branches need one type.** Two functions that return effects return different types, even if
  their signatures match. To choose between them, use `run_with` inside `Effect::from_env`. Running
  an effect that was received as an argument there also needs `R: Clone`, which references and `Arc`s
  satisfy.
- **An effect reserves space for its execution.** It is about as large as its future, and it is only
  `Send` if its future is.
- **Very deep programs need a higher recursion limit.** 40 nested combinators compile by default. 80
  need `#![recursion_limit = "256"]`.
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

### Planned

None of this exists yet:

- Procedural macros to generate the accessor traits. `efekt-macros` is an empty placeholder.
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
cargo expand -p efekt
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
