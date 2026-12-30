//! Turns programs into Rust.

use std::fmt::Write as _;

use crate::Program;
use crate::contract::Contract;
use crate::program::{
    CONDITIONS, Combination, Expression, Handling, Hidden, Label, OPERATORS, Operation, Pair,
    Target, Wrapper,
};

/// The services and other declarations that every program uses.
pub const RUNTIME: &str = include_str!("../programs/runtime.rs");

/// Macros that a function defines if it uses them. The compiler reports errors in their definition.
const MACROS: [(&str, &str); 5] = [
    ("leave!", "() => { return Ok(7) }"),
    ("fail!", "() => { Err::<i64, i64>(7)? }"),
    (
        "stop!",
        "() => { break }; ($value:expr) => { break $value }",
    ),
    (
        "read!",
        "($env:expr) => { $env.store().read().await.unwrap_or(0) }",
    ),
    ("identity!", "($value:expr) => { $value }"),
];

/// What a program is written with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    /// As `async fn`, without `efekt`.
    Plain,
    /// With `#[effect]`.
    Ungraded,
    /// With `#[effect]` and `#[effects]`.
    Graded,
}

impl Form {
    /// The name of the module that contains the program in this form.
    #[must_use]
    pub fn module(self) -> &'static str {
        match self {
            Self::Plain => "plain",
            Self::Ungraded => "ungraded",
            Self::Graded => "graded",
        }
    }
}

/// Writes the functions `f0`, `f1` and so on. Only [`Form::Graded`] uses the contracts.
#[must_use]
pub fn functions(program: &Program, form: Form, contracts: &[Contract]) -> Vec<String> {
    let list = |mut entries: Vec<String>| {
        if program.is_reversed {
            entries.reverse();
        }
        entries.join(", ")
    };
    let bodies = program.functions.iter().enumerate();
    let functions = bodies.map(|(index, body)| {
        let mut text = String::new();
        let environment = if form == Form::Plain {
            "env: &World"
        } else {
            ""
        };
        if form != Form::Plain {
            let services = list(["Store", "Remote", "Oracle"].map(str::to_owned).to_vec());
            let _ = writeln!(text, "#[effect]\n#[requires({services})]");
        }
        if form == Form::Graded {
            let _ = writeln!(text, "#[effects({})]", list(contracts[index].entries()));
        }
        let _ = writeln!(
            text,
            "pub async fn f{index}({environment}) -> Result<i64, i64> {{\n    \
             let mut total = 0;"
        );
        let renderer = Renderer {
            form,
            is_argument: false,
        };
        let mut statements = String::new();
        for statement in body {
            renderer.statement(&mut statements, statement, 1);
        }
        for (name, rules) in MACROS {
            if statements.contains(name) {
                let name = name.trim_end_matches('!');
                let _ = writeln!(text, "    macro_rules! {name} {{ {rules} }}");
            }
        }
        text.push_str(&statements);
        text.push_str("    Ok(total)\n}\n");
        text
    });
    functions.collect()
}

struct Renderer {
    form: Form,
    /// Whether this is the argument of a macro, which `#[effect]` does not change.
    is_argument: bool,
}

impl Renderer {
    fn statement(&self, text: &mut String, statement: &Expression, depth: usize) {
        let indentation = "    ".repeat(depth);
        let value = self.expression(statement, depth);
        let _ = writeln!(text, "{indentation}let x: i64 = {value};");
        let _ = writeln!(text, "{indentation}total = (total * 3 + x) % 1000;");
    }

    /// Writes statements and a value within braces.
    fn block(&self, statements: &[Expression], value: &str, depth: usize) -> String {
        let mut text = "{\n".to_owned();
        for statement in statements {
            self.statement(&mut text, statement, depth + 1);
        }
        let indentation = "    ".repeat(depth);
        if !value.is_empty() {
            let _ = writeln!(text, "{indentation}    {value}");
        }
        text + &indentation + "}"
    }

    #[expect(
        clippy::too_many_lines,
        reason = "there is one arm for each expression"
    )]
    fn expression(&self, expression: &Expression, depth: usize) -> String {
        let write = |expression: &Expression| self.expression(expression, depth);
        match expression {
            Expression::Number(number) => number.to_string(),
            Expression::Decide => "i64::from(env.oracle().decide())".to_owned(),
            Expression::Operate(operation, handling) => {
                format!("{}.await{}", call(*operation), suffix(*handling))
            }
            Expression::Discard(operation) => format!("{{ drop({}); 0 }}", call(*operation)),
            Expression::Call(function, handling) => {
                self.run(&self.function(*function)) + suffix(*handling)
            }
            Expression::Combine(combination, first, second, handling) => {
                self.combination(*combination, *first, *second) + suffix(*handling)
            }
            Expression::If(then, otherwise) => format!(
                "if env.oracle().decide() {{ {} }} else {{ {} }}",
                write(then),
                write(otherwise),
            ),
            Expression::Lazy(is_and, left, right) => format!(
                "i64::from(n({}) > 0 {} n({}) > 0)",
                write(left),
                if *is_and { "&&" } else { "||" },
                write(right),
            ),
            Expression::LetChain(first, second, body) => format!(
                "if let Some(x) = positive({}) && n({}) > 0 {{ x + n({}) }} else {{ 0 }}",
                write(first),
                write(second),
                write(body),
            ),
            Expression::Match(value, guard, arms) => {
                let [first, second, third] = &**arms;
                format!(
                    "match n({}).rem_euclid(3) {{ 0 => {}, 1 if n({}) > 0 => {}, _ => {} }}",
                    write(value),
                    write(first),
                    write(guard),
                    write(second),
                    write(third),
                )
            }
            Expression::LetElse(value, alternative) => format!(
                "{{ let Some(x) = positive({}) else {{ return Ok({}) }}; x }}",
                write(value),
                write(alternative),
            ),
            Expression::Block(label, statements, value) => {
                let value = self.expression(value, depth + 1);
                self::label(*label) + &self.block(statements, &value, depth)
            }
            Expression::Loop(label, statements) => {
                let block = self.block(statements, "", depth);
                let start = "{\n if !env.oracle().decide() { break 0; }\n";
                format!(
                    "{}loop {}",
                    self::label(*label),
                    block.replacen("{\n", start, 1)
                )
            }
            Expression::While(label, condition, statements) => format!(
                "{{ {}while env.oracle().decide() && n({}) > 0 {} 0 }}",
                self::label(*label),
                write(condition),
                self.block(statements, "", depth),
            ),
            Expression::For(label, count, statements) => format!(
                "{{ {}for _ in 0..{count} {} 0 }}",
                self::label(*label),
                self.block(statements, "", depth),
            ),
            Expression::Break(label, value) => {
                let value = value.as_deref().map(|value| format!(" ({})", write(value)));
                format!("break{}{}", target(*label), value.unwrap_or_default())
            }
            Expression::Continue(label) => format!("continue{}", target(*label)),
            Expression::Return(is_success, value) => {
                let variant = if *is_success { "Ok" } else { "Err" };
                format!("return {variant}({})", write(value))
            }
            Expression::Panic => "panic!()".to_owned(),
            Expression::Hidden(hidden) => match hidden {
                Hidden::Return => "leave!()",
                Hidden::Propagate => "fail!()",
                Hidden::Break(true) => "stop!(0)",
                Hidden::Break(false) => "stop!()",
                Hidden::Read => "read!(env)",
            }
            .to_owned(),
            Expression::Wrap(wrapper, value) => {
                let renderer = Self {
                    form: self.form,
                    is_argument: self.is_argument || *wrapper == Wrapper::MacroArgument,
                };
                let value = renderer.expression(value, depth);
                match wrapper {
                    Wrapper::Parentheses => format!("({value})"),
                    Wrapper::Negation => format!("-(-n({value}))"),
                    Wrapper::Cast => format!("(n({value}) as i64)"),
                    Wrapper::Reference => format!("*&n({value})"),
                    Wrapper::Field => format!("Number({value}).0"),
                    Wrapper::Element => format!("[0, {value}][1]"),
                    Wrapper::Repetition => format!("[{value}; 2][1]"),
                    Wrapper::Propagation => format!("Ok::<i64, i64>({value})?"),
                    Wrapper::Condition => format!("(if true {{ {value} }} else {{ 0 }})"),
                    Wrapper::Binding => format!("match n({value}) {{ y => y }}"),
                    Wrapper::MacroArgument => format!("identity!({value})"),
                }
            }
            Expression::Conditional(condition, value) => {
                let (condition, _) = CONDITIONS[*condition];
                format!(
                    "{{ let y = 0; #[{condition}] let y: i64 = {}; y }}",
                    write(value)
                )
            }
            Expression::Pair(pair, left, right) => {
                let (left, right) = (write(left), write(right));
                match pair {
                    Pair::Binary => format!("n({left}) * 2 + n({right})"),
                    Pair::Function => format!("pair({left}, {right})"),
                    Pair::Method => format!("Number({left}).pair({right})"),
                    Pair::Tuple => format!("tuple(({left}, {right}))"),
                    Pair::Array => format!("array([{left}, {right}])"),
                    Pair::Struct => format!("Both {{ left: {left}, right: {right} }}.pair()"),
                    Pair::Range => format!("range(n({left})..n({right}))"),
                    Pair::Index => format!("table({left})[at({right})]"),
                    Pair::Comparison => format!("i64::from(n({left}) < n({right}))"),
                }
            }
            Expression::Assign(index, value) => {
                format!(
                    "{{ let mut a = [5, 9]; a[at({})] = n({}); a[0] * 2 + a[1] }}",
                    write(index),
                    write(value)
                )
            }
            Expression::Compound(operator, target, index, value) => {
                let index = write(index);
                let (variable, place, sum) = match target {
                    Target::Primitive => ("[5, 9]", format!("a[at({index})]"), "a[0] * 2 + a[1]"),
                    Target::Indexed => (
                        "Grid([5, 9])",
                        format!("a[n({index})]"),
                        "a.0[0] * 2 + a.0[1]",
                    ),
                    Target::Overloaded => (
                        "[Overloaded(5), Overloaded(9)]",
                        format!("a[at({index})]"),
                        "a[0].0 * 2 + a[1].0",
                    ),
                };
                let operator = OPERATORS[*operator];
                let value = write(value);
                format!("{{ let mut a = {variable}; {place} {operator}= amount({value}); {sum} }}")
            }
        }
    }

    /// Awaits an effect.
    fn run(&self, effect: &str) -> String {
        if self.form == Form::Ungraded && self.is_argument {
            format!("{effect}.run_with(env).await")
        } else {
            format!("{effect}.await")
        }
    }

    fn function(&self, function: usize) -> String {
        let environment = if self.form == Form::Plain { "env" } else { "" };
        format!("f{function}({environment})")
    }

    fn combination(&self, combination: Combination, first: usize, second: usize) -> String {
        let first = self.function(first);
        let second = self.function(second);
        if self.form == Form::Plain {
            let arms = match combination {
                Combination::Map => "Ok(x) => Ok(x + 1), error => error".to_owned(),
                Combination::MapErr => "Err(x) => Err(x + 1), value => value".to_owned(),
                Combination::AndThen => {
                    format!("Ok(x) => {second}.await.map(|y| x + y), error => error")
                }
                Combination::OrElse => {
                    format!("Err(x) => {second}.await.map(|y| x + y), value => value")
                }
                Combination::Zip => {
                    format!("Ok(x) => {second}.await.map(|y| x * 2 + y), error => error")
                }
            };
            return format!("(match {first}.await {{ {arms} }})");
        }
        let combined = match combination {
            Combination::Map => "map(|x| x + 1)".to_owned(),
            Combination::MapErr => "map_err(|x| x + 1)".to_owned(),
            Combination::AndThen => format!("and_then(move |x| {second}.map(move |y| x + y))"),
            Combination::OrElse => format!("or_else(move |x| {second}.map(move |y| x + y))"),
            Combination::Zip => format!("zip({second}).map(|(x, y)| x * 2 + y)"),
        };
        self.run(&format!("{first}.{combined}"))
    }
}

fn call(operation: Operation) -> &'static str {
    match operation {
        Operation::Read => "env.store().read()",
        Operation::Write => "env.store().write()",
        Operation::Fetch => "env.remote().fetch()",
        Operation::Send => "env.remote().send()",
        Operation::Synchronize => "env.store().synchronize()",
        Operation::Cached => "env.store().cached()",
        Operation::Flush => "env.store().flush()",
    }
}

fn suffix(handling: Handling) -> &'static str {
    match handling {
        Handling::Propagate => "?",
        Handling::Ignore => ".unwrap_or(0)",
    }
}

fn target(label: Option<Label>) -> String {
    label.map_or_else(String::new, |label| format!(" {}", name(label)))
}

fn label(label: Option<Label>) -> String {
    label.map_or_else(String::new, |label| format!("{}: ", name(label)))
}

fn name(label: Label) -> String {
    let prefix = if label.is_raw { "r#" } else { "" };
    format!("'{prefix}l{}", label.name)
}
