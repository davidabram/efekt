//! Compiles and runs programs.
//!
//! Many programs share one crate, because starting the compiler takes longer than checking a
//! program. Errors are assigned to programs by their lines.

use std::fmt::Write as _;
use std::fs::{self, File};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io;
use std::path::{Path, PathBuf};
use std::process::{self, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};
use std::{env, error, fmt};

use crate::Program;
use crate::contract::Contract;
use crate::interpreter::{DECISIONS, EXECUTIONS};
use crate::render::{self, Form, RUNTIME};

/// The variable with the path of another checkout of `efekt` that the tests should use.
pub const SOURCE: &str = "EFEKT_TESTING_SOURCE";

/// The number of compilers in this process, each of which has a directory of its own.
static COMPILERS: AtomicUsize = AtomicUsize::new(0);

const TIME_LIMIT: Duration = Duration::from_mins(2);

/// The number of programs that are compiled together.
pub const BATCH: usize = 48;

/// The greatest number of compilers that run at the same time.
const PROCESSES: usize = 8;

/// The messages with which `efekt` rejects a contract. The last ones appear if a macro hides a jump or an
/// `.await`, because `#[effect]` puts macros into closures.
pub const REASONS: [&str; 15] = [
    "effect budget exceeded",
    "cannot establish a finite effect bound",
    "effect count mismatch",
    "undeclared effect",
    "cannot establish the order of effects",
    "is not the variant of `core::result::Result`",
    "let bindings cannot shadow constants",
    "`#[effects]` cannot",
    "`#[effects]` does not support",
    "expected `Contained",
    "`efekt::__private::DeclaredBeforeMacro`",
    "inside of a closure",
    "use of unreachable label",
    "operator can only be used in a closure",
    "only allowed inside `async`",
];

/// What the compiler reports about calls of a function whose contract it has rejected, because it does
/// not know their types.
const CONSEQUENCE: &str = "found for type `!`";

/// Removes errors that only follow from a rejected contract. The rejection itself always remains.
fn remove_consequences(errors: &mut Vec<(usize, String)>) {
    let is_rejection =
        |(_, message): &(usize, String)| REASONS.iter().any(|reason| message.contains(reason));
    if errors.iter().any(is_rejection) {
        errors.retain(|error| is_rejection(error) || !error.1.contains(CONSEQUENCE));
    }
}

/// Why nothing is known about a program. This never counts as a rejection.
#[derive(Debug)]
pub enum Failure {
    /// A file or a process could not be created.
    System(io::Error),
    /// The compiler or a program took too long.
    Timeout,
    /// The compiler reported something other than a violated contract.
    InvalidProgram(String),
    /// The compiler or a program crashed.
    Crash(String),
}

impl fmt::Display for Failure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::System(error) => write!(formatter, "the system reports an error: {error}"),
            Self::Timeout => write!(formatter, "the time limit was exceeded"),
            Self::InvalidProgram(messages) => {
                let is_error = |message: &&str| error(message).is_some();
                let errors: Vec<_> = messages.lines().filter(is_error).collect();
                write!(formatter, "invalid program:\n{}", errors.join("\n"))
            }
            Self::Crash(message) => write!(formatter, "crash:\n{message}"),
        }
    }
}

impl error::Error for Failure {}

impl From<io::Error> for Failure {
    fn from(error: io::Error) -> Self {
        Self::System(error)
    }
}

/// What the compiler says about the contract of a program.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Decision {
    /// The program is part of a crate that compiles.
    Accepted,
    /// The contract of the last function is rejected.
    Rejected(String),
    /// Only the contract of another function is rejected, so nothing is known about the last one.
    Undecided(String),
    /// The program is wrong for another reason, which is a mistake in the generator.
    Invalid(String),
}

/// A program with a contract for each function.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Subject {
    /// The program.
    pub program: Program,
    /// The contracts of its functions.
    pub contracts: Vec<Contract>,
}

impl Subject {
    /// The functions of the program with their contracts.
    #[must_use]
    pub fn source(&self) -> String {
        self.functions().concat()
    }

    /// Each function of the program with its contract.
    #[must_use]
    pub fn functions(&self) -> Vec<String> {
        render::functions(&self.program, Form::Graded, &self.contracts)
    }
}

/// A compiler with a compiled `efekt`.
pub struct Compiler {
    /// Where all compilers of this process have their directories.
    parent: PathBuf,
    directory: PathBuf,
    arguments: Vec<String>,
    runs: AtomicUsize,
}

impl Compiler {
    /// Compiles `efekt` in a directory, unless that has already happened.
    ///
    /// # Errors
    ///
    /// Fails if `efekt` does not compile.
    pub fn new(directory: &str) -> Result<Self, Failure> {
        let directory = Path::new(directory);
        let mut hasher = DefaultHasher::new();
        source().hash(&mut hasher);
        let target = format!("efekt-{:016x}", hasher.finish());
        let output = Command::new(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
            .args([
                "build",
                "--offline",
                "--locked",
                "--quiet",
                "--package=efekt",
            ])
            .args(["--message-format=json", "--target-dir"])
            .arg(directory.join(target))
            .current_dir(source())
            .output()?;
        if !output.status.success() {
            let messages = String::from_utf8_lossy(&output.stderr).into_owned();
            return Err(Failure::Crash(messages));
        }
        let messages = String::from_utf8_lossy(&output.stdout);
        let mut arguments = Vec::new();
        for file in messages.lines().flat_map(artifacts) {
            if let Some((parent, name)) = file.rsplit_once('/') {
                arguments.push(format!("-Ldependency={parent}"));
                if name == "libefekt.rlib" {
                    arguments.push(format!("--extern=efekt={file}"));
                }
            }
        }
        Ok(Self::create(directory.to_owned(), arguments))
    }

    fn create(parent: PathBuf, arguments: Vec<String>) -> Self {
        let number = COMPILERS.fetch_add(1, Ordering::Relaxed);
        Self {
            directory: parent.join(format!("programs-{}-{number}", process::id())),
            parent,
            arguments,
            runs: AtomicUsize::new(0),
        }
    }

    /// Compiles a library, and returns a compiler whose crates can use it with this name.
    ///
    /// # Errors
    ///
    /// Fails if the library does not compile.
    pub fn with_library(&self, name: &str, source: &str) -> Result<Self, Failure> {
        let mut compiler = Self::create(self.parent.clone(), self.arguments.clone());
        let library = Directory(compiler.directory.join("library"));
        fs::create_dir_all(&library.0)?;
        let options = [
            "--crate-type=lib",
            "--crate-name=library",
            "--emit=metadata",
        ];
        let messages = compiler.compile_in(&library, source, &options)?;
        if messages.lines().any(|message| error(message).is_some()) {
            return Err(Failure::InvalidProgram(messages));
        }
        let file = compiler.directory.join("liblibrary.rmeta");
        fs::rename(library.0.join("liblibrary.rmeta"), &file)?;
        compiler
            .arguments
            .push(format!("--extern={name}={}", file.display()));
        Ok(compiler)
    }

    /// The number of times the compiler was started.
    pub fn runs(&self) -> usize {
        self.runs.load(Ordering::Relaxed)
    }

    /// Checks the contracts of programs.
    ///
    /// # Errors
    ///
    /// Fails if the compiler does not finish.
    pub fn check(&self, subjects: &[Subject]) -> Result<Vec<Decision>, Failure> {
        in_batches(BATCH, subjects, |batch| self.check_batch(batch))
    }

    /// Runs programs in several forms, and returns what each execution of each form does.
    ///
    /// # Errors
    ///
    /// Fails if a program does not compile or run.
    pub fn run(
        &self,
        subjects: &[Subject],
        forms: &[Form],
    ) -> Result<Vec<Vec<Vec<String>>>, Failure> {
        in_batches(BATCH, subjects, |batch| self.run_batch(batch, forms))
    }

    /// Finds the errors in items that follow the same declarations.
    ///
    /// Each error comes with its line within the item. An error can hide others, so this compiles the
    /// items without errors again, until there is no error at all.
    ///
    /// # Errors
    ///
    /// Fails if the compiler does not finish, or if there is an error outside of the items.
    pub fn errors(
        &self,
        declarations: &str,
        items: &[String],
    ) -> Result<Vec<Vec<(usize, String)>>, Failure> {
        let mut errors = vec![Vec::new(); items.len()];
        loop {
            let mut source = declarations.to_owned();
            let mut line = source.lines().count();
            let mut starts = Vec::new();
            for (index, item) in items.iter().enumerate() {
                if errors[index].is_empty() {
                    starts.push((line, index));
                    source.push_str(item);
                    line += item.lines().count();
                }
            }
            if starts.is_empty() {
                return Ok(errors);
            }
            let messages = self.compile(&source, &["--crate-type=lib", "--emit=metadata"])?;
            let mut found = messages.lines().filter_map(error).peekable();
            if found.peek().is_none() {
                return Ok(errors);
            }
            for (line, message) in found {
                let position = starts.partition_point(|(start, _)| *start < line);
                let Some(position) = position.checked_sub(1) else {
                    return Err(Failure::InvalidProgram(messages));
                };
                let (start, index) = starts[position];
                errors[index].push((line - start, message.to_owned()));
            }
            errors.iter_mut().for_each(remove_consequences);
        }
    }

    fn check_batch(&self, subjects: &[Subject]) -> Result<Vec<Decision>, Failure> {
        let (sources, lines): (Vec<_>, Vec<_>) = subjects.iter().enumerate().map(module).unzip();
        let errors = self.errors(RUNTIME, &sources)?;
        let decisions = errors.into_iter().zip(lines).map(|(errors, last)| {
            let invalid = errors
                .iter()
                .find(|(_, message)| !REASONS.iter().any(|reason| message.contains(reason)));
            let rejected = errors.iter().find(|(line, _)| *line >= last);
            match (invalid, rejected, errors.first()) {
                (Some((_, message)), ..) => Decision::Invalid(message.clone()),
                (_, Some((_, message)), _) => Decision::Rejected(message.clone()),
                (.., Some((_, message))) => Decision::Undecided(message.clone()),
                _ => Decision::Accepted,
            }
        });
        Ok(decisions.collect())
    }

    fn run_batch(
        &self,
        subjects: &[Subject],
        forms: &[Form],
    ) -> Result<Vec<Vec<Vec<String>>>, Failure> {
        let mut source = RUNTIME.to_owned();
        let mut calls = String::new();
        for (index, subject) in subjects.iter().enumerate() {
            for form in forms {
                let functions = render::functions(&subject.program, *form, &subject.contracts);
                let module = form.module();
                let last = functions.len() - 1;
                let _ = writeln!(
                    source,
                    "pub mod {module}{index} {{ use super::*;\n{}}}",
                    functions.concat(),
                );
                let environment = (*form == Form::Plain).then_some("world");
                let call = render::call(&subject.program, last, environment);
                let run = if *form == Form::Plain {
                    ""
                } else {
                    ".run_with(world)"
                };
                let call = format!("{module}{index}::{call}{run}");
                let _ = writeln!(
                    calls,
                    "explore(\"{module}{index}\", {EXECUTIONS}, {DECISIONS}, \
                     |world| block_on(world, {call}));"
                );
            }
        }
        let _ = writeln!(
            source,
            "fn main() {{ std::panic::set_hook(Box::new(|_| {{}}));\n{calls}}}"
        );
        let output = self.run_crate(&source)?;
        let executions = |index: usize, form: &Form| {
            let prefix = format!("{}{index} ", form.module());
            let lines = output.lines();
            let lines = lines.filter_map(|line| line.strip_prefix(&prefix));
            lines.map(str::to_owned).collect()
        };
        let subjects = 0..subjects.len();
        let results =
            subjects.map(|index| forms.iter().map(|form| executions(index, form)).collect());
        Ok(results.collect())
    }

    /// Compiles and runs a crate, and returns its output.
    ///
    /// # Errors
    ///
    /// Fails if the crate does not compile or run.
    pub fn run_crate(&self, source: &str) -> Result<String, Failure> {
        let directory = self.directory()?;
        let messages = self.compile_in(&directory, source, &["-Cdebuginfo=0"])?;
        if messages.lines().any(|message| error(message).is_some()) {
            return Err(Failure::InvalidProgram(messages));
        }
        let mut program = Command::new(directory.0.join("program"));
        let (is_success, output, messages) = directory.execute(&mut program)?;
        if is_success {
            Ok(output)
        } else {
            Err(Failure::Crash(messages))
        }
    }

    /// Compiles a crate, and returns the messages of the compiler.
    ///
    /// # Errors
    ///
    /// Fails if the compiler does not finish.
    pub fn compile(&self, source: &str, options: &[&str]) -> Result<String, Failure> {
        self.compile_in(&self.directory()?, source, options)
    }

    fn compile_in(
        &self,
        directory: &Directory,
        source: &str,
        options: &[&str],
    ) -> Result<String, Failure> {
        let file = directory.0.join("program.rs");
        fs::write(&file, source)?;
        let mut command = Command::new(env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()));
        command
            .args(["--edition=2024", "--error-format=short", "--out-dir"])
            .arg(&directory.0)
            .args(&self.arguments)
            .args(options)
            .arg(&file);
        let (is_success, _, messages) = directory.execute(&mut command)?;
        let has_error = messages.lines().any(|message| error(message).is_some());
        if messages.contains("internal compiler error") || is_success == has_error {
            return Err(Failure::Crash(messages));
        }
        Ok(messages)
    }

    /// Creates a directory for one crate.
    fn directory(&self) -> Result<Directory, Failure> {
        let run = self.runs.fetch_add(1, Ordering::Relaxed);
        let directory = self.directory.join(run.to_string());
        fs::create_dir_all(&directory)?;
        Ok(Directory(directory))
    }
}

impl Drop for Compiler {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.directory);
    }
}

/// A directory that is removed after its use.
struct Directory(PathBuf);

impl Directory {
    /// Runs a process, and returns whether it succeeds, its output and its messages.
    fn execute(&self, command: &mut Command) -> Result<(bool, String, String), Failure> {
        let output = self.0.join("output");
        let messages = self.0.join("messages");
        let mut child = command
            .stdin(Stdio::null())
            .stdout(File::create(&output)?)
            .stderr(File::create(&messages)?)
            .spawn()?;
        let start = Instant::now();
        let status = loop {
            if let Some(status) = child.try_wait()? {
                break status;
            }
            if start.elapsed() > TIME_LIMIT {
                child.kill()?;
                child.wait()?;
                return Err(Failure::Timeout);
            }
            thread::sleep(Duration::from_millis(2));
        };
        let output = fs::read_to_string(output)?;
        let messages = fs::read_to_string(messages)?;
        Ok((status.success(), output, messages))
    }
}

impl Drop for Directory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Applies a function to parts of a list with this size, several of them at the same time.
///
/// # Errors
///
/// Fails if the function fails.
pub fn in_batches<T: Sync, R: Send>(
    size: usize,
    items: &[T],
    apply: impl Fn(&[T]) -> Result<Vec<R>, Failure> + Sync,
) -> Result<Vec<R>, Failure> {
    let batches: Vec<_> = items.chunks(size).collect();
    let available = thread::available_parallelism().map_or(1, usize::from);
    let next = AtomicUsize::new(0);
    let work = || {
        let mut results = Vec::new();
        while let Some(batch) = batches.get(next.fetch_add(1, Ordering::Relaxed)) {
            results.push((batch.as_ptr() as usize, apply(batch)));
        }
        results
    };
    let mut results = thread::scope(|scope| {
        let threads = available.div_ceil(2).min(PROCESSES).min(batches.len());
        let threads: Vec<_> = (0..threads).map(|_| scope.spawn(work)).collect();
        let results = threads.into_iter().flat_map(|thread| match thread.join() {
            Ok(results) => results,
            Err(payload) => std::panic::resume_unwind(payload),
        });
        results.collect::<Vec<_>>()
    });
    results.sort_by_key(|(position, _)| *position);
    let results: Result<Vec<_>, _> = results.into_iter().map(|(_, result)| result).collect();
    Ok(results?.into_iter().flatten().collect())
}

/// Writes a program into a module, and returns the line in which its last function starts.
fn module((index, subject): (usize, &Subject)) -> (String, usize) {
    let mut functions = subject.functions();
    let last = functions.pop().unwrap_or_default();
    let mut source = format!("pub mod p{index} {{ use super::*;\n{}", functions.concat());
    let line = source.lines().count() + 1;
    source.push_str(&last);
    source.push_str("}\n");
    (source, line)
}

/// The checkout of `efekt` that is tested.
#[must_use]
pub fn source() -> PathBuf {
    let default = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
    env::var_os(SOURCE).map_or_else(|| default.into(), PathBuf::from)
}

/// Finds the files in a message of Cargo about a compiled crate.
fn artifacts(message: &str) -> impl Iterator<Item = &str> {
    let files = message
        .split_once("\"filenames\":[")
        .and_then(|(_, files)| files.split_once(']'))
        .map_or("", |(files, _)| files);
    files.split(',').map(|file| file.trim_matches('"'))
}

/// Returns the line and the text of an error, as in `program.rs:1:2: error[E0277]: text`.
fn error(message: &str) -> Option<(usize, &str)> {
    let (location, text) = message.split_once(": error")?;
    let line = location.rsplit(':').nth(1)?.parse().ok()?;
    Some((line, text))
}

#[cfg(test)]
mod tests {
    use super::{CONSEQUENCE, REASONS, remove_consequences};

    #[test]
    fn only_a_rejection_can_have_consequences() {
        let consequence = (
            7,
            format!("[E0599]: no method named `unwrap_or` {CONSEQUENCE}"),
        );
        let other = (8, "[E0308]: mismatched types".to_owned());

        let mut errors = vec![consequence.clone()];
        remove_consequences(&mut errors);
        assert_eq!(errors, std::slice::from_ref(&consequence));

        for reason in REASONS {
            let rejection = (3, reason.to_owned());
            let mut errors = vec![consequence.clone(), other.clone(), rejection.clone()];
            remove_consequences(&mut errors);
            assert_eq!(errors, [other.clone(), rejection]);
        }
    }
}
