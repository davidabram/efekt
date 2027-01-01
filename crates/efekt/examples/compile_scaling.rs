//! Measures how long programs of different shapes take to compile when they become deeper.
//!
//! ```sh
//! cargo run --release -p efekt --example compile_scaling
//! cargo run --release -p efekt --example compile_scaling -- release incremental
//! cargo run --release -p efekt --example compile_scaling -- check "#[effect]" graded
//! cargo run --release -p efekt --example compile_scaling -- --efekt ../old/crates/efekt
//! ```
//!
//! The modes are `check`, `debug`, `release` and `incremental`, which edits a program and checks it
//! again. The names of shapes select them. Each number is the median of three runs, in milliseconds,
//! with every dependency already compiled. It includes Cargo, which `async fn` shows. The last column
//! is the deepest program that compiles with the default recursion limit. The others compile with a
//! higher one.
//!
//! In the shapes that begin with "steps" or "branches", the depth is the number of calls or branches
//! in a single function. "iterations" shows how many times a loop runs instead of a depth, and
//! "services" how many services a function requires.
//!
//! A program that takes longer than five seconds counts as one that does not compile.
//!
//! Compile times depend on the machine and on what else runs on it, so nothing tests them.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use std::{env, fs, io, process, thread};

const DEPTHS: &[usize] = &[1, 4, 8, 12, 20, 40];
const DEEPEST: usize = 64;
const RUNS: usize = 3;
const TIME_LIMIT: Duration = Duration::from_secs(5);

const LIBRARY: &str = r"
use efekt::{Computation, Effect, effect, service};

#[service]
pub trait Clock {
    async fn now(&self) -> u32;
}

#[service]
pub trait Store {
    async fn save(&self, value: u32);
}

#[effect]
#[requires(Clock)]
pub async fn load(id: u32) -> Result<u32, ()> {
    Ok(env.clock().now().await + id)
}

#[effect(env = 'env: R')]
pub async fn wrap<R: Copy, A: Default, E>(
    operation: Effect<impl Computation<R, Output = A, Error = E>>,
) -> Result<A, E> {
    Ok(operation.run_with(*env).await.unwrap_or_default())
}
";

const PROGRAM: &str = r"
use efekt::{Computation, Effect, Environment, effect};
use other::{Clock, HasClock, HasStore, Store};

struct Memory(u32);

impl Clock for Memory {
    async fn now(&self) -> u32 {
        std::future::ready(self.0).await
    }
}

impl Store for Memory {
    async fn save(&self, _: u32) {
        std::future::ready(()).await;
    }
}

#[derive(Environment)]
struct App {
    #[provides(Clock)]
    clock: Memory,
    #[provides(Store)]
    store: Memory,
}

#[effect]
#[requires(Clock)]
async fn load(id: u32) -> Result<u32, ()> {
    Ok(env.clock().now().await + id)
}

#[effect(env = 'env: R')]
async fn wrap<R: Copy, A: Default, E>(
    operation: Effect<impl Computation<R, Output = A, Error = E>>,
) -> Result<A, E> {
    Ok(operation.run_with(*env).await.unwrap_or_default())
}

fn assert_send<T: Send>(value: T) -> T {
    value
}

fn main() {
    let app = App { clock: Memory(1), store: Memory(2) };
    let mut future = std::pin::pin!(assert_send(program(&app)));
    let mut context = std::task::Context::from_waker(std::task::Waker::noop());
    assert!(future.as_mut().poll(&mut context).is_ready());
}
";

struct Shape {
    name: &'static str,
    /// Functions that every program of this shape shares.
    prelude: &'static str,
    /// A function of each level, where `{level}` calls `{inner}`.
    level: &'static str,
    /// What precedes everything else in the body of the program.
    start: &'static str,
    /// What precedes and follows the innermost operation, once for each level.
    around: (&'static str, &'static str),
    innermost: &'static str,
    run: &'static str,
    depths: &'static [usize],
    /// Returns what a program needs in addition to the parts that all depths share.
    generate: fn(usize) -> String,
}

const EFFECT: Shape = Shape {
    name: "",
    prelude: "",
    level: "",
    start: "",
    around: ("", ""),
    innermost: "load(1)",
    run: ".run_with(app)",
    depths: DEPTHS,
    generate: |_| String::new(),
};

/// Declares a number of services and a function with a contract that uses each of them.
fn services(count: usize) -> String {
    let bounds = (0..count).map(|service| format!("Label{service} = exactly(1), "));
    services_with(count, &bounds.collect::<String>(), "")
}

/// Like [`services`], but each effect has another bound for an error.
fn services_by_outcome(count: usize) -> String {
    let list = |bound: &str| {
        let bounds = (0..count).map(|service| format!("Label{service} = {bound}, "));
        bounds.collect::<String>()
    };
    let contract = format!(
        "on_ok({}), on_err({})",
        list("exactly(1)"),
        list("at_most(1)")
    );
    services_with(count, &contract, "if sum > 100 { return Err(()); } ")
}

fn services_with(count: usize, contract: &str, check: &str) -> String {
    let mut text = String::new();
    let list = |item: fn(usize) -> String| (0..count).map(item).collect::<String>();
    for service in 0..count {
        _ = write!(
            text,
            "struct Label{service}; #[efekt::service] trait Service{service} {{ \
             #[emits(Label{service})] async fn call(&self) -> u32; }} \
             impl Service{service} for Memory {{ async fn call(&self) -> u32 {{ self.0 }} }}"
        );
    }
    _ = write!(
        text,
        "#[derive(Environment)] struct Services {{ #[provides({})] memory: Memory }} \
         #[effect] #[requires({})] #[effects({contract})] async fn all() -> Result<u32, ()> {{ \
         let mut sum = 0; {} Ok(sum) }}",
        list(|service| format!("Service{service}, ")),
        list(|service| format!("Service{service}, ")),
        list(|service| format!("sum += env.service{service}().call().await; "))
            .replace("; ", &format!("; {check}")),
    );
    text
}

/// How a function creates and inspects several results, which are in variables in between.
struct Pending {
    /// What the function does at first.
    start: &'static str,
    /// The operation, and what surrounds the statement that stores its result.
    create: &'static str,
    /// What the function does with each of the results, the last one first if the flag is set.
    inspect: &'static str,
    is_reversed: bool,
    end: &'static str,
    /// The bounds for a success and for an error, which are exact.
    bounds: fn(usize) -> [[usize; 2]; 2],
}

const IN_ORDER: Pending = Pending {
    start: "",
    create: "let r{index} = twice().await; ",
    inspect: "sum += r{index}?; ",
    is_reversed: false,
    end: "",
    bounds: |count| [[2 * count, 2 * count], [count, 2 * count]],
};

const REVERSED: Pending = Pending {
    is_reversed: true,
    ..IN_ORDER
};

const INSPECTED_TWICE: Pending = Pending {
    inspect: "if r{index}.is_ok() { sum += 1; } sum += r{index}?; ",
    ..IN_ORDER
};

const MATCHED: Pending = Pending {
    inspect: "sum += match r{index} { Ok(value) => value, Err(()) => 0 }; ",
    end: "r0?;",
    bounds: |count| [[count + 1, 2 * count], [count, 2 * count]],
    ..IN_ORDER
};

const WITH_BRANCHES: Pending = Pending {
    create: "let r{index} = twice().await; if sum > 9 { sum += 1; } else { sum += 2; } ",
    ..IN_ORDER
};

const FROM_SCOPES: Pending = Pending {
    create: "let r{index} = { let inner = twice().await; let moved = inner; moved }; ",
    ..IN_ORDER
};

const IN_LOOPS: Pending = Pending {
    start: "for _ in 0..2 { for _ in 0..2 { ",
    end: "} }",
    bounds: |count| [[8 * count, 8 * count], [count, 8 * count]],
    ..IN_ORDER
};

const IGNORED: Pending = Pending {
    inspect: "let _ = r{index}; ",
    end: "twice().await?;",
    bounds: |count| [[count + 2, 2 * count + 2], [count + 1, 2 * count + 2]],
    ..IN_ORDER
};

/// Declares a function that stores a number of results, with a contract that is exact.
fn pending(count: usize, shape: &Pending) -> String {
    let text = |template: &str, index: usize| template.replace("{index}", &index.to_string());
    let create = (0..count).map(|index| text(shape.create, index));
    let mut inspect: Vec<_> = (0..count).map(|index| text(shape.inspect, index)).collect();
    if shape.is_reversed {
        inspect.reverse();
    }
    let [[least, most], [least_of_error, most_of_error]] = (shape.bounds)(count);
    format!(
        "#[effect] #[requires(Clock)] \
         #[effects(on_ok(Read = exactly(2)), on_err(Read = between(1, 2)))] \
         async fn twice() -> Result<u32, ()> {{ level_0(1).await?; level_0(1).await }} \
         #[effect] #[requires(Clock)] \
         #[effects(on_ok(Read = between({least}, {most})), \
                   on_err(Read = between({least_of_error}, {most_of_error})))] \
         async fn pending() -> Result<u32, ()> {{ let mut sum = 0; {}{}{}{} Ok(sum) }}",
        shape.start,
        create.collect::<String>(),
        inspect.concat(),
        shape.end,
    )
}

/// A function that performs another operation for each one that fails, whose contract is the same for
/// both outcomes. It looks at each result right after the operation, or after all of them.
fn recoveries(count: usize, is_pending: bool) -> String {
    let list = |item: &dyn Fn(usize) -> String| (0..count).map(item).collect::<String>();
    let create = |index| format!("let r{index} = twice().await; ");
    let inspect = |index| format!("if r{index}.is_err() {{ let _ = level_0(1).await; }} ");
    let body = if is_pending {
        list(&create) + &list(&inspect)
    } else {
        list(&|index| create(index) + &inspect(index))
    };
    let most = 3 * count;
    format!(
        "#[effect] #[requires(Clock)] \
         #[effects(on_ok(Read = exactly(2)), on_err(Read = between(1, 2)))] \
         async fn twice() -> Result<u32, ()> {{ level_0(1).await?; level_0(1).await }} \
         #[effect] #[requires(Clock)] #[effects(Read = at_most({most}))] \
         async fn pending() -> Result<u32, ()> {{ {body} Ok(1) }}",
    )
}

/// Like [`pending`], but each operation has an effect of its own.
fn pending_labels(count: usize) -> String {
    let mut text = String::new();
    let list = |item: &dyn Fn(usize) -> String| (0..count).map(item).collect::<String>();
    for index in 0..count {
        _ = write!(
            text,
            "struct Label{index}; \
             fn once{index}<R: HasClock>() -> Effect<impl Computation<R, Output = u32, \
             Error = (), Grade = efekt::grade!(Label{index} = exactly(1))>> {{ \
             load(1).assume_grade() }} \
             #[effect] #[requires(Clock)] \
             #[effects(on_ok(Label{index} = exactly(2)), on_err(Label{index} = between(1, 2)))] \
             async fn twice{index}() -> Result<u32, ()> {{ \
             once{index}().await?; once{index}().await }} "
        );
    }
    let contract = |bound: &str| list(&|index| format!("Label{index} = {bound}, "));
    _ = write!(
        text,
        "#[effect] #[requires(Clock)] #[effects(on_ok({}), on_err({}))] \
         async fn pending() -> Result<u32, ()> {{ let mut sum = 0; {}{} Ok(sum) }}",
        contract("exactly(2)"),
        contract("between(1, 2)"),
        list(&|index| format!("let r{index} = twice{index}().await; ")),
        list(&|index| format!("sum += r{index}?; ")),
    );
    text
}

/// The numbers of results that a function stores before it inspects the first one.
const RESULTS: &[usize] = &[1, 2, 4, 8, 12, 16, 20, 32, 40];

const PENDING: Shape = Shape {
    prelude: GRADED,
    innermost: "pending()",
    depths: RESULTS,
    ..EFFECT
};

const GRADED: &str = "pub struct Read; type Once = efekt::grade!(Read = exactly(1)); \
                      fn level_0<R: HasClock>(id: u32) \
                      -> Effect<impl Computation<R, Output = u32, Error = (), Grade = Once>> { \
                      load(id).assume_grade() }";

const SHAPES: [Shape; 41] = [
    Shape {
        name: "async fn",
        prelude: "async fn level_0(app: &App, id: u32) -> Result<u32, ()> { \
                  Ok(app.clock().now().await + id) }",
        level: "async fn level_{level}(app: &App, id: u32) -> Result<u32, ()> { \
                Ok(level_{inner}(app, id).await? + 1) }",
        innermost: "level_{depth}(app, 1)",
        run: "",
        ..EFFECT
    },
    Shape {
        name: "#[effect]",
        prelude: "use load as level_0;",
        level: "#[effect] #[requires(Clock)] async fn level_{level}(id: u32) -> Result<u32, ()> { \
                Ok(level_{inner}(id).await? + 1) }",
        innermost: "level_{depth}(1)",
        ..EFFECT
    },
    Shape {
        name: "graded",
        prelude: GRADED,
        level: "#[effect] #[requires(Clock)] #[effects(Read = exactly(1))] \
                async fn level_{level}(id: u32) -> Result<u32, ()> { \
                Ok(level_{inner}(id).await? + 1) }",
        innermost: "level_{depth}(1)",
        ..EFFECT
    },
    Shape {
        name: "from_env",
        prelude: "use load as level_0;",
        level: "fn level_{level}<R: HasClock>(id: u32) \
                -> Effect<impl Computation<R, Output = u32, Error = ()>> { \
                Effect::from_env(async move |env: &R| \
                Ok(level_{inner}(id).run_with(env).await? + 1)) }",
        innermost: "level_{depth}(1)",
        ..EFFECT
    },
    Shape {
        name: "and_then",
        around: ("", ".and_then(|id| load(id))"),
        ..EFFECT
    },
    Shape {
        name: "map",
        around: ("", ".map(|value| value + 1)"),
        ..EFFECT
    },
    Shape {
        name: "or_else",
        around: ("", ".or_else(|()| load(1))"),
        ..EFFECT
    },
    Shape {
        name: "argument",
        around: ("wrap(", ")"),
        ..EFFECT
    },
    Shape {
        name: "graded arg.",
        prelude: "pub struct Read; type Once = efekt::grade!(Read = exactly(1)); \
                  #[effect(env = 'env: R')] #[effects(Read = exactly(1))] \
                  async fn graded<R: Copy, A: Default, E>(\
                  operation: Effect<impl Computation<R, Output = A, Error = E, Grade = Once>>) \
                  -> Result<A, E> { Ok(env.provide_to(operation).await.unwrap_or_default()) }",
        around: ("graded(", ")"),
        innermost: "load(1).assume_grade()",
        ..EFFECT
    },
    Shape {
        name: "passed on",
        prelude: "use wrap as level_0;",
        level: "#[effect(env = 'env: R')] async fn level_{level}<R: Copy, A: Default, E>(\
                operation: Effect<impl Computation<R, Output = A, Error = E>>) -> Result<A, E> { \
                level_{inner}(operation).run_with(*env).await }",
        innermost: "level_{depth}(load(1))",
        ..EFFECT
    },
    Shape {
        name: "two services",
        prelude: "#[effect(env = 'env: R')] #[requires(Clock, Store)] async fn stored<R: Copy, E>(\
                  operation: Effect<impl Computation<R, Output = u32, Error = E>>) \
                  -> Result<u32, E> { let value = operation.run_with(*env).await?; \
                  env.store().save(value).await; Ok(value + env.clock().now().await) }",
        around: ("stored(", ")"),
        ..EFFECT
    },
    Shape {
        name: "other crate",
        around: ("other::wrap(", ")"),
        innermost: "other::load(1)",
        ..EFFECT
    },
    Shape {
        name: "steps, async",
        prelude: "async fn load_natively(app: &App, id: u32) -> Result<u32, ()> { \
                  Ok(app.clock().now().await + id) }",
        start: "async fn steps(app: &App) -> Result<u32, ()> { let mut sum = 0; ",
        around: ("sum += load_natively(app, 1).await?; ", ""),
        innermost: "Ok(sum) } steps(app)",
        run: "",
        ..EFFECT
    },
    Shape {
        name: "steps, effect",
        start: "#[effect] #[requires(Clock)] async fn steps() -> Result<u32, ()> { let mut sum = 0; ",
        around: ("sum += load(1).await?; ", ""),
        innermost: "Ok(sum) } steps()",
        ..EFFECT
    },
    Shape {
        name: "steps, graded",
        prelude: GRADED,
        start: "#[effect] #[requires(Clock)] #[effects(Read = at_most(100))] \
                async fn steps() -> Result<u32, ()> { let mut sum = 0; ",
        around: ("sum += level_0(1).await?; ", ""),
        innermost: "Ok(sum) } steps()",
        ..EFFECT
    },
    Shape {
        name: "steps, loops",
        prelude: GRADED,
        start: "#[effect] #[requires(Clock)] #[effects(Read = unlimited)] \
                async fn steps() -> Result<u32, ()> { let mut sum = 0; ",
        around: ("for id in 0..4 { sum += level_0(id).await?; } ", ""),
        innermost: "Ok(sum) } steps()",
        ..EFFECT
    },
    Shape {
        name: "branches",
        prelude: GRADED,
        start: "#[effect] #[requires(Clock)] #[effects(Read = at_most(100))] \
                async fn branches() -> Result<u32, ()> { let mut sum = 0; ",
        around: (
            "if sum % 2 == 0 { sum += level_0(1).await?; } \
             else if level_0(2).await? > 9 { return Ok(sum); } ",
            "",
        ),
        innermost: "Ok(sum) } branches()",
        depths: &[1, 4, 8, 16, 32],
        ..EFFECT
    },
    Shape {
        name: "nested loops",
        prelude: GRADED,
        start: "#[effect] #[requires(Clock)] #[effects(Read = unlimited)] \
                async fn nested() -> Result<u32, ()> { let mut sum = 0; ",
        around: ("for id in 0..4 { ", "}"),
        innermost: "sum += level_0(id).await?;",
        run: " Ok(sum) } nested().run_with(app)",
        depths: &[1, 2, 4, 8],
        ..EFFECT
    },
    Shape {
        name: "nested jumps",
        prelude: GRADED,
        start: "#[effect] #[requires(Clock)] #[effects(Read = unlimited)] \
                async fn nested() -> Result<u32, ()> { let mut sum = 0; ",
        around: (
            "for id in 0..4 { if level_0(id).await? > 9 { continue; } ",
            "if level_0(id).await? > 9 { break; } }",
        ),
        innermost: "sum += level_0(id).await?;",
        run: " Ok(sum) } nested().run_with(app)",
        depths: &[1, 2, 4, 8],
        ..EFFECT
    },
    Shape {
        name: "iterations",
        prelude: GRADED,
        start: "#[effect] #[requires(Clock)] #[effects(Read = exactly({depth}))] \
                async fn repeat() -> Result<u32, ()> { let mut sum = 0; \
                for id in 0..{depth} { sum += level_0(id).await.unwrap_or(1); if sum > 9 { sum = 0; } } ",
        innermost: "Ok(sum) } repeat()",
        depths: &[1, 10, 100, 1_000, 10_000, 1_000_000, 1_000_000_000],
        ..EFFECT
    },
    Shape {
        name: "services",
        innermost: "async { all().run_with(&Services { memory: Memory(1) }).await }",
        run: "",
        depths: &[1, 5, 10, 20, 40],
        generate: services,
        ..EFFECT
    },
    Shape {
        name: "ok/err",
        prelude: GRADED,
        level: "#[effect] #[requires(Clock)] \
                #[effects(on_ok(Read = exactly(1)), on_err(Read = at_most(1)))] \
                async fn level_{level}(id: u32) -> Result<u32, ()> { \
                Ok(level_{inner}(id).await? + 1) }",
        innermost: "level_{depth}(1)",
        ..EFFECT
    },
    Shape {
        name: "ok/err steps",
        prelude: GRADED,
        start: "#[effect] #[requires(Clock)] \
                #[effects(on_ok(Read = exactly({depth})), on_err(Read = between(1, {depth})))] \
                async fn steps() -> Result<u32, ()> { let mut sum = 0; ",
        around: ("sum += level_0(1).await?; ", ""),
        innermost: "Ok(sum) } steps()",
        ..EFFECT
    },
    Shape {
        name: "ok/err branch",
        prelude: GRADED,
        start: "#[effect] #[requires(Clock)] \
                #[effects(on_ok(Read = at_most(100)), on_err(Read = between(1, 100)))] \
                async fn branches() -> Result<u32, ()> { let mut sum = 0; ",
        around: (
            "if sum % 2 == 0 { sum += level_0(1).await?; } \
             else if level_0(2).await? > 9 { return Ok(sum); } ",
            "",
        ),
        innermost: "Ok(sum) } branches()",
        depths: &[1, 4, 8, 16, 32],
        ..EFFECT
    },
    Shape {
        name: "ok/err match",
        prelude: GRADED,
        start: "#[effect] #[requires(Clock)] \
                #[effects(on_ok(Read = between(1, 100)), on_err(Read = exactly({depth})))] \
                async fn matches() -> Result<u32, ()> { ",
        around: (
            "match level_0(1).await { Ok(value) => return Ok(value), Err(()) => {} } ",
            "",
        ),
        innermost: "Err(()) } matches()",
        depths: &[1, 4, 8, 16, 32],
        ..EFFECT
    },
    Shape {
        name: "ok/err loops",
        prelude: GRADED,
        start: "#[effect] #[requires(Clock)] \
                #[effects(on_ok(Read = at_least(4)), on_err(Read = at_least(1)))] \
                async fn nested() -> Result<u32, ()> { let mut sum = 0; ",
        around: ("for id in 0..4 { ", "}"),
        innermost: "sum += level_0(id).await?;",
        run: " Ok(sum) } nested().run_with(app)",
        depths: &[1, 2, 4, 8],
        ..EFFECT
    },
    Shape {
        name: "ok/err jumps",
        prelude: GRADED,
        start: "#[effect] #[requires(Clock)] \
                #[effects(on_ok(Read = at_least(1)), on_err(Read = at_least(1)))] \
                async fn nested() -> Result<u32, ()> { let mut sum = 0; ",
        around: (
            "for id in 0..4 { if level_0(id).await? > 9 { continue; } ",
            "if level_0(id).await? > 9 { break; } }",
        ),
        innermost: "sum += level_0(id).await?;",
        run: " Ok(sum) } nested().run_with(app)",
        depths: &[1, 2, 4, 8],
        ..EFFECT
    },
    Shape {
        name: "ok/err often",
        prelude: GRADED,
        start: "#[effect] #[requires(Clock)] \
                #[effects(on_ok(Read = exactly({depth})), on_err(Read = between(1, {depth})))] \
                async fn repeat() -> Result<u32, ()> { let mut sum = 0; \
                for id in 0..{depth} { sum += level_0(id).await?; if sum > 9 { sum = 0; } } ",
        innermost: "Ok(sum) } repeat()",
        depths: &[1, 10, 100, 1_000, 10_000, 1_000_000, 1_000_000_000],
        ..EFFECT
    },
    Shape {
        name: "ok/err labels",
        innermost: "async { all().run_with(&Services { memory: Memory(1) }).await }",
        run: "",
        depths: &[1, 5, 10, 20, 40],
        generate: services_by_outcome,
        ..EFFECT
    },
    Shape {
        name: "pending async",
        prelude: "async fn twice(app: &App) -> Result<u32, ()> { Ok(app.clock().now().await) }",
        start: "async fn pending(app: &App) -> Result<u32, ()> { let mut sum = 0; ",
        around: ("let result = twice(app).await; ", "sum += result?; "),
        innermost: "",
        run: "Ok(sum) } pending(app)",
        depths: RESULTS,
        ..EFFECT
    },
    Shape {
        name: "pending",
        generate: |count| pending(count, &IN_ORDER),
        ..PENDING
    },
    Shape {
        name: "p. reversed",
        generate: |count| pending(count, &REVERSED),
        ..PENDING
    },
    Shape {
        name: "p. labels",
        generate: pending_labels,
        ..PENDING
    },
    Shape {
        name: "p. twice",
        generate: |count| pending(count, &INSPECTED_TWICE),
        ..PENDING
    },
    Shape {
        name: "p. match",
        generate: |count| pending(count, &MATCHED),
        ..PENDING
    },
    Shape {
        name: "p. branches",
        generate: |count| pending(count, &WITH_BRANCHES),
        ..PENDING
    },
    Shape {
        name: "p. scopes",
        generate: |count| pending(count, &FROM_SCOPES),
        ..PENDING
    },
    Shape {
        name: "p. loops",
        generate: |count| pending(count, &IN_LOOPS),
        ..PENDING
    },
    Shape {
        name: "p. ignored",
        generate: |count| pending(count, &IGNORED),
        ..PENDING
    },
    Shape {
        name: "recoveries",
        generate: |count| recoveries(count, false),
        ..PENDING
    },
    Shape {
        name: "p. recoveries",
        generate: |count| recoveries(count, true),
        ..PENDING
    },
];

impl Shape {
    fn program(&self, depth: usize, recursion_limit: Option<usize>) -> String {
        let mut program = String::from("#![allow(dead_code, unused_imports)]\n");
        if let Some(limit) = recursion_limit {
            _ = writeln!(program, "#![recursion_limit = \"{limit}\"]");
        }
        program.push_str(PROGRAM);
        program.push_str(self.prelude);
        program.push_str(&(self.generate)(depth));
        let levels = if self.level.is_empty() { 0 } else { depth };
        for level in 1..=levels {
            let function = self.level.replace("{level}", &level.to_string());
            program.push_str(&function.replace("{inner}", &(level - 1).to_string()));
        }
        let (before, after) = self.around;
        let repetitions = if before.is_empty() && after.is_empty() {
            0
        } else {
            depth
        };
        let [start, innermost] =
            [self.start, self.innermost].map(|text| text.replace("{depth}", &depth.to_string()));
        _ = write!(
            program,
            "\nfn program(app: &App) -> impl Future<Output = Result<u32, ()>> {{ {start}{}{innermost}{}{} }}\n",
            before.repeat(repetitions),
            after.repeat(repetitions),
            self.run,
        );
        program.replace('\'', "\"")
    }
}

/// A package outside of the workspace, whose only binary changes for each measurement.
struct Package(PathBuf);

impl Package {
    fn create(efekt: &Path) -> io::Result<Self> {
        let package =
            Self(env::temp_dir().join(format!("efekt-compile-scaling-{}", process::id())));
        let efekt = efekt.canonicalize()?;
        let dependency = format!("efekt = {{ path = {:?} }}\n", efekt.display().to_string());
        let header = "version = \"0.0.0\"\nedition = \"2024\"\n\n[dependencies]\n";
        fs::create_dir_all(package.0.join("src"))?;
        fs::create_dir_all(package.0.join("other/src"))?;
        fs::write(
            package.0.join("Cargo.toml"),
            format!(
                "[package]\nname = \"program\"\n{header}{dependency}other = {{ path = \"other\" }}\n\
                 \n[workspace]\n"
            ),
        )?;
        fs::write(
            package.0.join("other/Cargo.toml"),
            format!("[package]\nname = \"other\"\n{header}{dependency}"),
        )?;
        fs::write(
            package.0.join("other/src/lib.rs"),
            LIBRARY.replace('\'', "\""),
        )?;
        Ok(package)
    }

    fn write(&self, program: &str) -> io::Result<()> {
        fs::write(self.0.join("src/main.rs"), program)
    }

    /// Returns how long Cargo took, or nothing if it failed or exceeded the time limit.
    fn cargo(&self, arguments: &[&str], incremental: bool) -> io::Result<Option<Duration>> {
        let start = Instant::now();
        let mut command = Command::new(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        let mut cargo = command
            .args(arguments)
            .arg("--quiet")
            .current_dir(&self.0)
            .env("CARGO_TARGET_DIR", self.0.join("target"))
            .env("CARGO_INCREMENTAL", if incremental { "1" } else { "0" })
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        while start.elapsed() < TIME_LIMIT {
            if let Some(status) = cargo.try_wait()? {
                return Ok(status.success().then(|| start.elapsed()));
            }
            thread::sleep(Duration::from_millis(1));
        }
        if cfg!(unix) {
            let group = format!("-{}", cargo.id());
            Command::new("kill")
                .args(["-KILL", "--", &group])
                .status()?;
        }
        cargo.kill()?;
        cargo.wait()?;
        Ok(None)
    }

    fn measure(&self, mode: &str, program: &str) -> io::Result<Option<Duration>> {
        let arguments: &[&str] = match mode {
            "debug" => &["build"],
            "release" => &["build", "--release"],
            _ => &["check"],
        };
        let incremental = mode == "incremental";
        let mut times = Vec::new();
        for run in 0..RUNS {
            if incremental {
                self.write(program)?;
                self.cargo(arguments, true)?;
            }
            self.write(&format!("{program}\nfn edited_{run}() {{}}\n"))?;
            let Some(time) = self.cargo(arguments, incremental)? else {
                return Ok(None);
            };
            times.push(time);
        }
        times.sort();
        Ok(Some(times[RUNS / 2]))
    }

    /// Finds the deepest program that compiles with the default recursion limit.
    fn deepest(&self, shape: &Shape) -> io::Result<usize> {
        let (mut compiles, mut fails) = (0, DEEPEST + 1);
        while fails - compiles > 1 {
            let depth = usize::midpoint(compiles, fails);
            self.write(&shape.program(depth, None))?;
            if self.cargo(&["build"], false)?.is_some() {
                compiles = depth;
            } else {
                fails = depth;
            }
        }
        Ok(compiles)
    }
}

impl Drop for Package {
    fn drop(&mut self) {
        _ = fs::remove_dir_all(&self.0);
    }
}

fn main() -> io::Result<()> {
    let mut modes = Vec::new();
    let mut shapes: Vec<&Shape> = Vec::new();
    let mut efekt = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let mut arguments = env::args().skip(1);
    while let Some(argument) = arguments.next() {
        match &*argument {
            "check" | "debug" | "release" | "incremental" => modes.push(argument),
            "--efekt" => efekt = arguments.next().map(PathBuf::from).unwrap_or(efekt),
            name => {
                let Some(shape) = SHAPES.iter().find(|shape| shape.name == name) else {
                    let message = format!("unknown argument `{name}`");
                    return Err(io::Error::new(io::ErrorKind::InvalidInput, message));
                };
                shapes.push(shape);
            }
        }
    }
    if modes.is_empty() {
        modes.extend(["check", "debug"].map(String::from));
    }
    if shapes.is_empty() {
        shapes.extend(&SHAPES);
    }

    let package = Package::create(&efekt)?;
    for mode in &modes {
        package.measure(mode, &SHAPES[0].program(1, None))?;
        let mut depths: &[usize] = &[];
        for shape in &shapes {
            if depths != shape.depths {
                depths = shape.depths;
                print!("\n{mode:<14}");
                for depth in depths {
                    print!(
                        "{depth:>width$}",
                        width = 8.max(depth.to_string().len() + 1)
                    );
                }
                let has_deepest = *mode == modes[0] && depths == DEPTHS;
                println!("{}", if has_deepest { "   deepest" } else { "" });
            }
            print!("{:<14}", shape.name);
            let mut is_too_deep = false;
            for &depth in depths {
                let time = if is_too_deep {
                    None
                } else {
                    package.measure(mode, &shape.program(depth, Some(4096)))?
                };
                is_too_deep = time.is_none();
                let time = time.map_or("-".to_owned(), |time| time.as_millis().to_string());
                print!("{time:>width$}", width = 8.max(depth.to_string().len() + 1));
            }
            if *mode == modes[0] && depths == DEPTHS {
                match package.deepest(shape)? {
                    DEEPEST => print!("{DEEPEST:>9}+"),
                    depth => print!("{depth:>10}"),
                }
            }
            println!();
        }
    }
    Ok(())
}
