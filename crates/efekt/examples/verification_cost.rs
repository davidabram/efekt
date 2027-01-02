//! Measures how much longer the compiler takes because a contract has to be verified.
//!
//! ```sh
//! cargo run --release -p efekt --example verification_cost
//! cargo run --release -p efekt --example verification_cost -- incremental "ids.len()"
//! cargo run --release -p efekt --example verification_cost -- --efekt ../old/crates/efekt --efekt crates/efekt
//! cargo run --release -p efekt --example verification_cost -- --sources /tmp/programs
//! ```
//!
//! Each workload is a program with many functions that do the same. It is measured with its contracts, and
//! as a control without any `#[effects]`. The difference is what the verification costs. The modes are
//! `check`, `release` and `incremental`, which edits one function and checks the program again.
//!
//! Each number is the median of five runs in milliseconds, with every dependency already compiled. It
//! includes Cargo. With several checkouts of `efekt`, the runs alternate between them, and the last column
//! compares the last checkout with the first one.
//!
//! The programs need what this version of `efekt` supports. To compare it with an older one, run the example
//! of the older checkout.
//!
//! `--sources` only writes the programs, for example to compile them with a profiler.
//!
//! Compile times depend on the machine and on what else runs on it, so nothing tests them. Other programs
//! for a single function that becomes larger are in `compile_scaling`.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use std::{env, fs, io, process};

/// The number of functions in each program.
const FUNCTIONS: usize = 200;
const RUNS: usize = 5;

const DECLARATIONS: &str = "\
#![allow(dead_code, unused_imports)]
use efekt::{effect, service};
use library::{HasStore, Read, Store, Write};
";

const LIBRARY: &str = "\
use efekt::{effect, service};

pub struct Read;
pub struct Write;

#[service]
pub trait Store {
    #[emits(Read)]
    async fn read(&self, id: u64) -> Result<u64, ()>;
    #[emits(Write)]
    async fn write(&self, id: u64) -> Result<u64, ()>;
}

#[effect]
#[requires(Store)]
#[effects(Read = exactly(ids.len()))]
pub async fn read_all(ids: &[u64]) -> Result<(), ()> {
    for id in ids {
        let _ = env.store().read(*id).await;
    }
    Ok(())
}

#[effect]
#[requires(Store)]
#[effects(Read = exactly(from.len()), Write = exactly(to.len()))]
pub async fn copy(from: &[u64], to: &[u64]) -> Result<(), ()> {
    for id in from {
        let _ = env.store().read(*id).await;
    }
    for id in to {
        let _ = env.store().write(*id).await;
    }
    Ok(())
}

pub const PAGE: usize = 20;

#[effect]
#[requires(Store)]
#[effects(Read = exactly(ids.len().min(PAGE)))]
pub async fn read_page(ids: &[u64]) -> Result<(), ()> {
    for id in ids.iter().take(PAGE) {
        let _ = env.store().read(*id).await;
    }
    Ok(())
}
";

/// A program of which every function does the same.
struct Workload {
    group: &'static str,
    name: &'static str,
    /// Functions that all others call.
    shared: &'static str,
    /// The function with the number `{n}`.
    function: &'static str,
}

const WORKLOADS: &[Workload] = &[
    Workload {
        group: "Numeric",
        name: "1",
        shared: "",
        function: "\
#[effect] #[requires(Store)] #[effects(Read = exactly(1))]
pub async fn f{n}(id: u64) -> Result<u64, ()> { env.store().read(id).await }
",
    },
    Workload {
        group: "Numeric",
        name: "3",
        shared: "",
        function: "\
#[effect] #[requires(Store)] #[effects(Read = exactly(3))]
pub async fn f{n}(ids: &[u64]) -> Result<(), ()> {
    for id in 0..3 { let _ = env.store().read(id).await; }
    Ok(())
}
",
    },
    Workload {
        group: "Numeric",
        name: "100",
        shared: "",
        function: "\
#[effect] #[requires(Store)] #[effects(Read = exactly(100))]
pub async fn f{n}(ids: &[u64]) -> Result<(), ()> {
    for id in 0..100 { let _ = env.store().read(id).await; }
    Ok(())
}
",
    },
    Workload {
        group: "Symbolic",
        name: "ids.len()",
        shared: "",
        function: "\
#[effect] #[requires(Store)] #[effects(Read = exactly(ids.len()))]
pub async fn f{n}(ids: &[u64]) -> Result<(), ()> {
    for id in ids { let _ = env.store().read(*id).await; }
    Ok(())
}
",
    },
    Workload {
        group: "Symbolic",
        name: "ids.len() * 2",
        shared: "",
        function: "\
#[effect] #[requires(Store)] #[effects(Read = exactly(ids.len() * 2))]
pub async fn f{n}(ids: &[u64]) -> Result<(), ()> {
    for id in ids {
        let _ = env.store().read(*id).await;
        let _ = env.store().read(*id).await;
    }
    Ok(())
}
",
    },
    Workload {
        group: "Symbolic",
        name: "users.len() + orders.len()",
        shared: "",
        function: "\
#[effect] #[requires(Store)] #[effects(Read = exactly(users.len() + orders.len()))]
pub async fn f{n}(users: &[u64], orders: &[u64]) -> Result<(), ()> {
    for id in users { let _ = env.store().read(*id).await; }
    for id in orders { let _ = env.store().read(*id).await; }
    Ok(())
}
",
    },
    Workload {
        group: "Composition",
        name: "two calls",
        shared: "\
#[effect] #[requires(Store)] #[effects(Read = exactly(ids.len()))]
pub async fn one(ids: &[u64]) -> Result<(), ()> {
    for id in ids { let _ = env.store().read(*id).await; }
    Ok(())
}
",
        function: "\
#[effect] #[requires(Store)] #[effects(Read = exactly(ids.len() * 2))]
pub async fn f{n}(ids: &[u64]) -> Result<(), ()> {
    let _ = one(ids).await;
    let _ = one(ids).await;
    Ok(())
}
",
    },
    Workload {
        group: "Composition",
        name: "five operations",
        shared: "",
        function: "\
#[effect] #[requires(Store)] #[effects(Read = exactly(4), Write = exactly(1))]
pub async fn f{n}(id: u64) -> Result<u64, ()> {
    let _ = env.store().read(id).await;
    let _ = env.store().read(id).await;
    let _ = env.store().read(id).await;
    let _ = env.store().read(id).await;
    env.store().write(id).await
}
",
    },
    Workload {
        group: "Composition",
        name: "nested functions",
        shared: "\
#[effect] #[requires(Store)] #[effects(Read = exactly(1))]
pub async fn load(id: u64) -> Result<u64, ()> { env.store().read(id).await }
#[effect] #[requires(Store)] #[effects(Read = at_most(2), Write = at_most(1))]
pub async fn change(id: u64) -> Result<u64, ()> {
    let value = load(id).await?;
    let other = load(value).await?;
    env.store().write(other).await
}
",
        function: "\
#[effect] #[requires(Store)] #[effects(Read = between(1, 3), Write = at_most(1))]
pub async fn f{n}(id: u64) -> Result<u64, ()> {
    let value = load(id).await?;
    change(value).await
}
",
    },
    Workload {
        group: "Control flow",
        name: "branches",
        shared: "",
        function: "\
#[effect] #[requires(Store)] #[effects(Read = between(1, 2), Write = at_most(1))]
pub async fn f{n}(id: u64) -> Result<u64, ()> {
    let value = env.store().read(id).await?;
    if value > 7 {
        env.store().write(value).await
    } else {
        env.store().read(value).await
    }
}
",
    },
    Workload {
        group: "Control flow",
        name: "loop with an exit",
        shared: "",
        function: "\
#[effect] #[requires(Store)] #[effects(Read = at_most(10), Write = at_most(1))]
pub async fn f{n}(id: u64) -> Result<u64, ()> {
    for id in 0..10 {
        if env.store().read(id).await? == 7 { break; }
    }
    env.store().write(id).await
}
",
    },
    Workload {
        group: "Outcome-sensitive",
        name: "on_ok and on_err",
        shared: "",
        function: "\
#[effect] #[requires(Store)]
#[effects(Read = exactly(1), on_ok(Write = exactly(1)), on_err(Write = at_most(1)))]
pub async fn f{n}(id: u64) -> Result<u64, ()> {
    let value = env.store().read(id).await?;
    env.store().write(value).await
}
",
    },
    Workload {
        group: "Outcome-sensitive",
        name: "stored result",
        shared: "",
        function: "\
#[effect] #[requires(Store)]
#[effects(Read = exactly(1), on_ok(Write = exactly(0)), on_err(Write = exactly(1)))]
pub async fn f{n}(id: u64) -> Result<u64, ()> {
    let result = env.store().read(id).await;
    if result.is_err() { let _ = env.store().write(id).await; }
    result
}
",
    },
    Workload {
        group: "Cross-crate",
        name: "two calls of a library",
        shared: "use library::read_all as all;\n",
        function: "\
#[effect] #[requires(Store)] #[effects(Read = exactly(ids.len() * 2))]
pub async fn f{n}(ids: &[u64]) -> Result<(), ()> {
    let _ = all(ids).await;
    let _ = library::read_all(ids).await;
    Ok(())
}
",
    },
    Workload {
        group: "Cross-crate",
        name: "exchanged arguments",
        shared: "",
        function: "\
#[effect] #[requires(Store)] #[effects(Read = exactly(to.len()), Write = exactly(from.len()))]
pub async fn f{n}(from: &[u64], to: &[u64]) -> Result<(), ()> {
    library::copy(to, from).await
}
",
    },
    Workload {
        group: "Cases",
        name: "guard",
        shared: "",
        function: "\
#[effect] #[requires(Store)] #[effects(Read = at_most(ids.len()))]
pub async fn f{n}(ids: &[u64]) -> Result<(), ()> {
    if ids.is_empty() { return Ok(()); }
    let _ = env.store().read(ids[0]).await;
    Ok(())
}
",
    },
    Workload {
        group: "Cases",
        name: "loop that ends after an operation",
        shared: "",
        function: "\
#[effect] #[requires(Store)] #[effects(Read = at_most(ids.len()))]
pub async fn f{n}(ids: &[u64]) -> Result<(), ()> {
    for id in ids {
        if *id > 0 { env.store().read(*id).await?; return Ok(()); }
    }
    Ok(())
}
",
    },
    Workload {
        group: "Cases",
        name: "head and tail",
        shared: "",
        function: "\
#[effect] #[requires(Store)] #[effects(Read = exactly(ids.len()))]
pub async fn f{n}(ids: &[u64]) -> Result<(), ()> {
    let Some((head, tail)) = ids.split_first() else { return Ok(()); };
    let _ = env.store().read(*head).await;
    library::read_all(tail).await
}
",
    },
    Workload {
        group: "Dataflow",
        name: "stored condition",
        shared: "",
        function: "\
#[effect] #[requires(Store)] #[effects(Read = at_most(ids.len()))]
pub async fn f{n}(ids: &[u64]) -> Result<(), ()> {
    let count = ids.len();
    let has_ids = count > 0;
    if has_ids { env.store().read(ids[0]).await?; }
    Ok(())
}
",
    },
    Workload {
        group: "Dataflow",
        name: "slice pattern",
        shared: "",
        function: "\
#[effect] #[requires(Store)] #[effects(Read = at_most(ids.len()))]
pub async fn f{n}(ids: &[u64]) -> Result<(), ()> {
    let [first, rest @ ..] = ids else { return Ok(()); };
    env.store().read(*first).await?;
    library::read_all(rest).await
}
",
    },
    Workload {
        group: "Iterators",
        name: "take",
        shared: "",
        function: "\
#[effect] #[requires(Store)] #[effects(Read = at_most(10))]
pub async fn f{n}(ids: &[u64]) -> Result<(), ()> {
    for id in ids.iter().take(10) { env.store().read(*id).await?; }
    Ok(())
}
",
    },
    Workload {
        group: "Iterators",
        name: "take and skip",
        shared: "",
        function: "\
#[effect] #[requires(Store)] #[effects(Read = exactly(ids.len()))]
pub async fn f{n}(ids: &[u64]) -> Result<(), ()> {
    for id in ids.iter().take(10) { let _ = env.store().read(*id).await; }
    for id in ids.iter().skip(10) { let _ = env.store().read(*id).await; }
    Ok(())
}
",
    },
    Workload {
        group: "Piecewise",
        name: "min",
        shared: "",
        function: "\
#[effect] #[requires(Store)] #[effects(Read = exactly(ids.len().min(10)))]
pub async fn f{n}(ids: &[u64]) -> Result<(), ()> {
    for id in ids.iter().take(10) { let _ = env.store().read(*id).await; }
    Ok(())
}
",
    },
    Workload {
        group: "Piecewise",
        name: "window",
        shared: "",
        function: "\
#[effect] #[requires(Store)] #[effects(Read = exactly(ids.len().saturating_sub(10).min(20)))]
pub async fn f{n}(ids: &[u64]) -> Result<(), ()> {
    for id in ids.iter().skip(10).take(20) { let _ = env.store().read(*id).await; }
    Ok(())
}
",
    },
    Workload {
        group: "Piecewise",
        name: "window with constants",
        shared: "const OFFSET: usize = 10;\nconst SIZE: usize = 20;\n",
        function: "\
#[effect] #[requires(Store)] #[effects(Read = exactly(ids.len().saturating_sub(OFFSET).min(SIZE)))]
pub async fn f{n}(ids: &[u64]) -> Result<(), ()> {
    for id in ids.iter().skip(OFFSET).take(SIZE) { let _ = env.store().read(*id).await; }
    Ok(())
}
",
    },
    Workload {
        group: "Piecewise",
        name: "pages of a library",
        shared: "use library::PAGE;\n",
        function: "\
#[effect] #[requires(Store)] #[effects(Read = exactly(from.len().min(PAGE) + to.len().min(20)))]
pub async fn f{n}(from: &[u64], to: &[u64]) -> Result<(), ()> {
    let _ = library::read_page(to).await;
    library::read_page(from).await
}
",
    },
    Workload {
        group: "Piecewise",
        name: "min(1_000_000)",
        shared: "",
        function: "\
#[effect] #[requires(Store)] #[effects(Read = exactly(ids.len().min(1_000_000)))]
pub async fn f{n}(ids: &[u64]) -> Result<(), ()> {
    for id in ids.iter().take(1_000_000) { let _ = env.store().read(*id).await; }
    Ok(())
}
",
    },
    Workload {
        group: "Large coefficient",
        name: "1_000_000",
        shared: "",
        function: "\
#[effect] #[requires(Store)] #[effects(Read = exactly(1_000_000))]
pub async fn f{n}(ids: &[u64]) -> Result<(), ()> {
    for id in 0..1_000_000 { let _ = env.store().read(id).await; }
    Ok(())
}
",
    },
    Workload {
        group: "Large coefficient",
        name: "ids.len() * 1_000_000",
        shared: "",
        function: "\
#[effect] #[requires(Store)] #[effects(Read = exactly(ids.len() * 1_000_000))]
pub async fn f{n}(ids: &[u64]) -> Result<(), ()> {
    for id in ids {
        for _ in 0..1_000_000 { let _ = env.store().read(*id).await; }
    }
    Ok(())
}
",
    },
];

impl Workload {
    fn program(&self, is_graded: bool) -> String {
        let functions = (0..FUNCTIONS).map(|n| self.function.replace("{n}", &n.to_string()));
        let program = format!(
            "{DECLARATIONS}{}{}",
            self.shared,
            functions.collect::<String>()
        );
        if is_graded {
            program
        } else {
            without_contracts(&program)
        }
    }
}

/// Removes each `#[effects(...)]`.
fn without_contracts(program: &str) -> String {
    let mut parts = program.split("#[effects(");
    let first = parts.next().unwrap_or_default().to_owned();
    parts.fold(first, |rest, part| {
        rest + part.split_once(")]").map_or("", |(_, after)| after)
    })
}

/// A package outside of the workspace that uses a certain checkout of `efekt`.
struct Package(PathBuf);

impl Package {
    fn create(efekt: &Path, number: usize) -> io::Result<Self> {
        let name = format!("efekt-verification-cost-{}-{number}", process::id());
        let package = Self(env::temp_dir().join(name));
        let efekt = efekt.canonicalize()?.display().to_string();
        let header = "version = \"0.0.0\"\nedition = \"2024\"\n\n[dependencies]\n";
        let dependency = format!("efekt = {{ path = {efekt:?} }}\n");
        for directory in ["src", "library/src"] {
            fs::create_dir_all(package.0.join(directory))?;
        }
        let manifest = format!(
            "[package]\nname = \"program\"\n{header}{dependency}library = {{ path = \"library\" }}\n\n\
             [workspace]\n"
        );
        fs::write(package.0.join("Cargo.toml"), manifest)?;
        let manifest = format!("[package]\nname = \"library\"\n{header}{dependency}");
        fs::write(package.0.join("library/Cargo.toml"), manifest)?;
        fs::write(package.0.join("library/src/lib.rs"), LIBRARY)?;
        Ok(package)
    }

    fn cargo(&self, mode: &str, program: &str) -> io::Result<Duration> {
        fs::write(self.0.join("src/lib.rs"), program)?;
        let arguments: &[&str] = match mode {
            "release" => &["build", "--release", "--quiet"],
            _ => &["check", "--quiet"],
        };
        let start = Instant::now();
        let output = Command::new(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
            .args(arguments)
            .current_dir(&self.0)
            .env("CARGO_TARGET_DIR", self.0.join("target"))
            .env(
                "CARGO_INCREMENTAL",
                if mode == "incremental" { "1" } else { "0" },
            )
            .stdout(Stdio::null())
            .output()?;
        let time = start.elapsed();
        if output.status.success() {
            Ok(time)
        } else {
            let messages = String::from_utf8_lossy(&output.stderr).into_owned();
            Err(io::Error::other(messages))
        }
    }

    /// Measures a program that differs from that of any other run.
    fn measure(&self, mode: &str, program: &str, run: usize) -> io::Result<Duration> {
        if mode == "incremental" {
            self.cargo(mode, program)?;
            let (before, after) = program.rsplit_once("{\n").unwrap_or((program, ""));
            return self.cargo(
                mode,
                &format!("{before}{{\n    let _edited = {run};\n{after}"),
            );
        }
        self.cargo(mode, &format!("{program}\nfn edited_{run}() {{}}\n"))
    }
}

impl Drop for Package {
    fn drop(&mut self) {
        _ = fs::remove_dir_all(&self.0);
    }
}

fn median(mut times: Vec<Duration>) -> f64 {
    times.sort();
    times[times.len() / 2].as_secs_f64() * 1000.0
}

/// The times of a program without and with its contracts, for each checkout.
type Costs = Vec<[f64; 2]>;

fn print(name: &str, costs: &[[f64; 2]]) {
    print!("{name:<36}");
    for [ungraded, graded] in costs {
        let overhead = graded - ungraded;
        print!("{ungraded:>10.0}{graded:>8.0}{overhead:>9.0}");
    }
    if let [[before, before_graded], .., [after, after_graded]] = costs {
        let reduction = 1.0 - (after_graded - after) / (before_graded - before);
        print!("{:>10.0} %", reduction * 100.0);
    }
    println!();
}

fn measure(packages: &[Package], mode: &str, workload: &Workload) -> io::Result<Costs> {
    let programs = [false, true].map(|is_graded| workload.program(is_graded));
    let mut times = vec![[Vec::new(), Vec::new()]; packages.len()];
    for run in 0..RUNS {
        for (package, times) in packages.iter().zip(&mut times) {
            for (program, times) in programs.iter().zip(times) {
                times.push(package.measure(mode, program, run)?);
            }
        }
    }
    Ok(times.into_iter().map(|times| times.map(median)).collect())
}

fn write_sources(directory: &Path, workloads: &[&Workload]) -> io::Result<()> {
    fs::create_dir_all(directory)?;
    fs::write(directory.join("library.rs"), LIBRARY)?;
    for workload in workloads {
        let name: String = workload
            .name
            .chars()
            .filter(|c| c.is_alphanumeric() || *c == '_')
            .collect();
        for (kind, is_graded) in [("ungraded", false), ("graded", true)] {
            let file = directory.join(format!("{name}-{kind}.rs"));
            fs::write(file, workload.program(is_graded))?;
        }
    }
    Ok(())
}

fn main() -> io::Result<()> {
    let mut modes = Vec::new();
    let mut workloads: Vec<&Workload> = Vec::new();
    let mut checkouts = Vec::new();
    let mut sources = None;
    let mut arguments = env::args().skip(1);
    while let Some(argument) = arguments.next() {
        match &*argument {
            "check" | "release" | "incremental" => modes.push(argument),
            "--efekt" => checkouts.extend(arguments.next().map(PathBuf::from)),
            "--sources" => sources = arguments.next().map(PathBuf::from),
            name => {
                let named = WORKLOADS.iter();
                let named =
                    named.filter(|workload| workload.name == name || workload.group == name);
                let length = workloads.len();
                workloads.extend(named);
                if workloads.len() == length {
                    let message = format!("unknown argument `{name}`");
                    return Err(io::Error::new(io::ErrorKind::InvalidInput, message));
                }
            }
        }
    }
    if modes.is_empty() {
        modes.push("check".to_owned());
    }
    if workloads.is_empty() {
        workloads.extend(WORKLOADS);
    }
    if checkouts.is_empty() {
        checkouts.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")));
    }
    if let Some(directory) = sources {
        return write_sources(&directory, &workloads);
    }

    let packages = checkouts.iter().enumerate();
    let packages: io::Result<Vec<_>> = packages
        .map(|(number, efekt)| Package::create(efekt, number))
        .collect();
    let packages = packages?;
    for mode in &modes {
        for package in &packages {
            package.cargo(mode, "")?;
        }
        print!("\n{mode:<36}");
        for _ in &packages {
            print!("{:>10}{:>8}{:>9}", "without", "with", "overhead");
        }
        println!(
            "{}",
            if packages.len() > 1 {
                "   reduction"
            } else {
                ""
            }
        );
        let mut groups: Vec<(&str, Costs)> = Vec::new();
        for workload in &workloads {
            let costs = measure(&packages, mode, workload)?;
            print(workload.name, &costs);
            let group = groups.iter().position(|(name, _)| *name == workload.group);
            let group = group.unwrap_or_else(|| {
                groups.push((workload.group, vec![[0.0; 2]; packages.len()]));
                groups.len() - 1
            });
            add(&mut groups[group].1, &costs);
        }
        println!();
        let mut total = vec![[0.0; 2]; packages.len()];
        for (name, costs) in &groups {
            print(name, costs);
            add(&mut total, costs);
        }
        print("all of them", &total);
    }
    Ok(())
}

fn add(total: &mut Costs, costs: &Costs) {
    for (total, costs) in total.iter_mut().zip(costs) {
        for (total, cost) in total.iter_mut().zip(costs) {
            *total += cost;
        }
    }
}
