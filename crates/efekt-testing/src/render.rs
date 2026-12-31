//! Turns programs into Rust.

use std::cell::RefCell;
use std::fmt::Write as _;

use crate::Program;
use crate::contract::Contract;
use crate::program::{
    Access, Arm, Binding, CONDITIONS, Combination, Condition, Conversion, Declaration, Expression,
    Fallible, Handling, Hidden, Label, OPERATORS, Operation, Pair, Parameters, Part, Pattern,
    Range, Setting, Spelled, Spelling, Target, Wrapper,
};

/// The services and other declarations that every program uses.
pub const RUNTIME: &str = include_str!("../programs/runtime.rs");

/// Macros that a function defines if it uses them. The compiler reports errors in their definition.
const MACROS: [(&str, &str); 6] = [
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
    (
        "assign!",
        "($place:expr, $value:expr) => { $place = $value }",
    ),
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
        let (generics, parameters, conditions, start) = declare(program.parameters(index));
        let separator = if environment.is_empty() || parameters.is_empty() {
            ""
        } else {
            ", "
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
            "pub async fn f{index}{generics}({environment}{separator}{parameters}) \
             -> Result<i64, i64>{conditions} {{\n    let mut total = {start};"
        );
        let bindings = RefCell::new(Vec::new());
        let renderer = Renderer {
            program,
            form,
            is_argument: false,
            bindings: &bindings,
        };
        let mut statements = String::new();
        for statement in body {
            renderer.statement(&mut statements, statement, 1);
        }
        let result = match program.result(index) {
            Some(result) => renderer.end(result, 1, true),
            None => "Ok(total)".to_owned(),
        };
        let _ = writeln!(statements, "    {result}");
        for (name, rules) in MACROS {
            if statements.contains(name) {
                let name = name.trim_end_matches('!');
                let _ = writeln!(text, "    macro_rules! {name} {{ {rules} }}");
            }
        }
        text.push_str(&statements);
        text.push_str("}\n");
        let mut text = by_a_macro(index, text);
        if is_passed(program, index) {
            let contract = (form == Form::Graded).then(|| list(contracts[index].entries()));
            text.push_str(&pass(index, contract.as_deref()));
        }
        text
    });
    functions.collect()
}

/// Calls a function. The environment is an argument of an ordinary `async fn` only.
#[must_use]
pub fn call(program: &Program, function: usize, environment: Option<&str>) -> String {
    let arguments = match program.parameters(function) {
        Parameters::None => None,
        Parameters::Generic => Some("0_u8"),
        Parameters::Borrowed => Some("&0, \"\""),
        Parameters::Array => Some("[0, 0]"),
    };
    let arguments: Vec<_> = environment.into_iter().chain(arguments).collect();
    format!("f{function}({})", arguments.join(", "))
}

/// The generic parameters, the parameters, the `where` clause and the initial value of a function.
fn declare(parameters: Parameters) -> (&'static str, &'static str, &'static str, &'static str) {
    match parameters {
        Parameters::None => ("", "", "", "0"),
        Parameters::Generic => ("<T>", "start: T", " where T: Into<i64>", "start.into()"),
        Parameters::Borrowed => (
            "<'a, 'b: 'a>",
            "start: &'a i64, name: &'b str",
            "",
            "*start + name.len() as i64",
        ),
        Parameters::Array => (
            "<const N: usize>",
            "start: [i64; N]",
            "",
            "start.iter().sum::<i64>()",
        ),
    }
}

/// Whether another function passes this one as an argument.
fn is_passed(program: &Program, function: usize) -> bool {
    let mut results = program.all_results().into_iter();
    let mut is_passed =
        results.any(|result| matches!(result, Fallible::Pass(passed) if passed == function));
    program.clone().visit(&mut |expression| {
        is_passed |= matches!(expression, Expression::Pass(passed, _) if *passed == function);
    });
    is_passed
}

/// Writes a function that awaits an effect that it receives, with the same contract as the effect.
fn pass(function: usize, contract: Option<&str>) -> String {
    let (attribute, grade, body) = match contract {
        Some(contract) => (
            format!("#[effects({contract})]\n"),
            format!(", Grade = grade!({contract})"),
            "env.provide_to(effect).await",
        ),
        None => (String::new(), String::new(), "effect.run_with(*env).await"),
    };
    format!(
        "#[effect(env = \"env: R\")]\n{attribute}\
         pub async fn pass{function}<R: Copy>(\
         effect: Effect<impl Computation<R, Output = i64, Error = i64{grade}>>\
         ) -> Result<i64, i64> {{\n    {body}\n}}\n"
    )
}

struct Renderer<'a> {
    program: &'a Program,
    form: Form,
    /// Whether this is the argument of a macro, which `#[effect]` does not change.
    is_argument: bool,
    /// The variables that can be used here, unless another one hides them.
    bindings: &'a RefCell<Vec<Binding>>,
}

impl Renderer<'_> {
    /// Writes a statement that introduces a variable, and what follows it in the same block.
    fn bind(
        &self,
        binding: &Binding,
        value: &Fallible,
        statements: &[Expression],
        depth: usize,
        end: impl FnOnce() -> String,
    ) -> String {
        let is_typed = matches!(binding.declaration, Declaration::Typed | Declaration::Late);
        let value = self.result(value, depth, is_typed);
        let name = spell(binding, binding.is_raw);
        let indentation = "    ".repeat(depth);
        let mut text = String::new();
        if let Some(condition) = binding.flipped {
            let (condition, _) = CONDITIONS[condition];
            let (value, borrow) = match binding.declaration {
                Declaration::Borrowed => (format!("*{name}"), "&"),
                _ => (name.clone(), ""),
            };
            let _ = writeln!(
                text,
                "{indentation}#[{condition}] let {name} = {borrow}flip({value});"
            );
        }
        self.bindings.borrow_mut().push(*binding);
        for statement in statements {
            self.statement(&mut text, statement, depth);
        }
        let end = end();
        self.bindings.borrow_mut().pop();
        let is_expression = text.is_empty() && !end.starts_with("let ");
        let _ = writeln!(text, "{indentation}{end}");
        match binding.declaration {
            Declaration::Plain => format!("{indentation}let {name} = {value};\n{text}"),
            Declaration::Typed => {
                format!("{indentation}let {name}: Result<i64, i64> = {value};\n{text}")
            }
            Declaration::Borrowed => format!("{indentation}let {name} = &({value});\n{text}"),
            Declaration::Mutable => format!("{indentation}let mut {name} = {value};\n{text}"),
            Declaration::Late => format!(
                "{indentation}let value = {value}; \
                 let {name}: Result<i64, i64>; {name} = value;\n{text}"
            ),
            Declaration::Tuple => format!("{indentation}let ({name}, _) = ({value}, 0);\n{text}"),
            Declaration::Arm if is_expression => {
                format!("{indentation}match {value} {{ {name} => {end} }}\n")
            }
            Declaration::Arm => {
                format!("{indentation}match {value} {{ {name} => {{\n{text}{indentation}}} }}\n")
            }
            Declaration::MutableArm => format!(
                "{indentation}match {value} {{ mut {name} => {{\n{text}{indentation}}} }}\n"
            ),
            Declaration::Condition => format!(
                "{indentation}if let {name} = {value} {{\n{text}{indentation}}} \
                 else {{ unreachable!() }}\n"
            ),
        }
    }

    /// Writes the last part of a block. Variables that it introduces can belong to that block.
    fn end(&self, value: &Fallible, depth: usize, is_typed: bool) -> String {
        match value {
            Fallible::Let(binding, value, statements, end) if binding.is_flat => {
                let end = || self.end(end, depth, is_typed);
                let text = self.bind(binding, value, statements, depth, end);
                text.trim().to_owned()
            }
            _ => self.result(value, depth, is_typed),
        }
    }

    /// The variable with this identity, which has to be visible under its name.
    fn binding(&self, id: usize) -> Binding {
        let bindings = self.bindings.borrow();
        let binding = bindings.iter().rfind(|binding| binding.id == id);
        let binding = *binding.expect("the program only refers to variables that exist");
        let is_same = |other: &&Binding| {
            (other.name, other.is_argument) == (binding.name, binding.is_argument)
        };
        let innermost = bindings.iter().rfind(is_same);
        let is_visible = innermost.is_some_and(|innermost| innermost.id == id);
        assert!(is_visible, "another variable hides {binding:?}");
        binding
    }

    fn local(&self, id: usize, access: Access) -> String {
        let binding = self.binding(id);
        let mut name = spell(&binding, access == Access::Raw);
        if binding.declaration == Declaration::Borrowed {
            name.insert(0, '*');
        }
        match access {
            Access::Plain | Access::Raw if binding.declaration == Declaration::Borrowed => {
                format!("({name})")
            }
            Access::Plain | Access::Raw => name,
            Access::Parentheses => format!("({name})"),
            Access::Block => format!("({{ {name} }})"),
            Access::Dereference => format!("(*&{name})"),
            Access::Closure => format!("(|| {name})()"),
            Access::Tuple => format!("({name}, 0).0"),
        }
    }

    /// Writes the receiver of a method that borrows it.
    fn receiver(&self, value: &Fallible, depth: usize) -> String {
        match value {
            Fallible::Local(id, Access::Plain) => spell(&self.binding(*id), false),
            _ => self.operand(value, depth),
        }
    }

    /// Writes a statement that changes a variable, and has the value 0.
    fn set(&self, id: usize, setting: Setting, value: &Fallible, depth: usize) -> String {
        let is_typed = setting == Setting::Assignment;
        let value = self.result(value, depth, is_typed);
        let name = spell(&self.binding(id), false);
        match setting {
            Setting::Assignment => format!("{{ {name} = {value}; 0 }}"),
            Setting::Pattern => format!("{{ ({name}, _) = ({value}, 0); 0 }}"),
            Setting::Reference => {
                format!("{{ let value = {value}; let place = &mut {name}; *place = value; 0 }}")
            }
            Setting::Closure => format!("{{ let value = {value}; (|| {name} = value)(); 0 }}"),
            Setting::Macro => format!("{{ let value = {value}; assign!({name}, value); 0 }}"),
        }
    }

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
                format!("{}.await{}", call_of(*operation), suffix(*handling))
            }
            Expression::Discard(operation) => format!("{{ drop({}); 0 }}", call_of(*operation)),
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
            Expression::Range(label, range, statements) => {
                let mut block = self.block(statements, "", depth);
                block.insert_str(1, " let i = i as i64;");
                let (definition, range) = self::range(*range);
                let label = self::label(*label);
                format!("{{ {definition}{label}for i in {range} {block} 0 }}")
            }
            Expression::Let(binding, value, statements, end) => {
                let end = || self.expression(end, depth + 1);
                let text = self.bind(binding, value, statements, depth + 1, end);
                format!("{{\n{text}{}}}", "    ".repeat(depth))
            }
            Expression::Set(id, setting, value) => self.set(*id, *setting, value, depth),
            Expression::Variable => "i".to_owned(),
            Expression::Bound => "v".to_owned(),
            Expression::Propagate(value) => format!("{}?", self.operand(value, depth)),
            Expression::Ignore(value) => format!("{}.unwrap_or(0)", self.operand(value, depth)),
            Expression::Exit(value) => format!("return {}", self.result(value, depth, true)),
            Expression::Judge(value, arms) => self.arms(value, arms, depth, &write),
            Expression::Require(spelled, is_success, part, value, alternative) => {
                let pattern = Pattern::Variant(*spelled, *is_success, *part, false);
                let output = if *part == Part::Bound { "v" } else { "0" };
                format!(
                    "{{ let {} = {} else {{ return {} }}; {output} }}",
                    self::pattern(pattern, value),
                    self.operand(value, depth),
                    self.result(alternative, depth, true),
                )
            }
            Expression::Replace(value) => {
                format!("{{ r = {}; 0 }}", self.result(value, depth, true))
            }
            Expression::Branch(condition, then, otherwise) => format!(
                "if {} {{ {} }} else {{ {} }}",
                self.condition(condition, depth),
                write(then),
                write(otherwise),
            ),
            Expression::Repeat(label, condition, statements) => format!(
                "{{ {}while {} && env.oracle().decide() {} 0 }}",
                self::label(*label),
                self.within_chain(condition, depth),
                self.block(statements, "", depth),
            ),
            Expression::Until(label, is_repeated, statements, value) => {
                let end = format!("break ({});", self.expression(value, depth + 1));
                let end = if *is_repeated {
                    format!("if !env.oracle().decide() {{ {end} }}")
                } else {
                    end
                };
                let block = self.block(statements, &end, depth);
                format!("{}loop {block}", self::label(*label))
            }
            Expression::Pass(function, handling) => {
                self.run(&self.pass(*function)) + suffix(*handling)
            }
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
                    is_argument: self.is_argument || *wrapper == Wrapper::MacroArgument,
                    ..*self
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

    /// Writes an expression whose value is a `Result`.
    ///
    /// If the type is not known from the context, the constructors state it.
    fn result(&self, expression: &Fallible, depth: usize, is_typed: bool) -> String {
        let write = |expression: &Fallible| self.result(expression, depth, is_typed);
        match expression {
            Fallible::Operate(operation) => format!("{}.await", call_of(*operation)),
            Fallible::Call(function) => self.run(&self.function(*function)),
            Fallible::Combine(combination, first, second) => {
                self.combination(*combination, *first, *second)
            }
            Fallible::Pass(function) => self.run(&self.pass(*function)),
            Fallible::Construct(spelled, is_success, value) => {
                let value = self.expression(value, depth);
                let types = if is_typed { "" } else { "::<i64, i64>" };
                match spelled {
                    Spelled::Swapped | Spelled::SwappedLate => {
                        let name = if *is_success { "Err" } else { "Ok" };
                        let removed = if *spelled == Spelled::SwappedLate {
                            format!("#[cfg(any())] return {name}(0); ")
                        } else {
                            String::new()
                        };
                        format!(
                            "{{ let x: i64 = {value}; \
                             {{ use swapped::{{Err, Ok}}; {removed}{name}{types}(x) }} }}"
                        )
                    }
                    Spelled::Function => {
                        let name = if *is_success { "success" } else { "failure" };
                        format!("{name}({value})")
                    }
                    Spelled::Alias => format!("{}({value})", variant(*spelled, *is_success)),
                    _ => format!("{}{types}({value})", variant(*spelled, *is_success)),
                }
            }
            Fallible::Match(value, arms) => self.arms(value, arms, depth, &write),
            Fallible::If(condition, then, otherwise) => format!(
                "if {} {{ {} }} else {{ {} }}",
                self.condition(condition, depth),
                write(then),
                write(otherwise),
            ),
            Fallible::Early(condition, then, otherwise) => format!(
                "'early: {{ if {} {{ break 'early {}; }} {} }}",
                self.condition(condition, depth),
                self.operand(then, depth),
                write(otherwise),
            ),
            Fallible::Block(statements, value) => {
                let value = self.result(value, depth + 1, is_typed);
                self.block(statements, &value, depth)
            }
            Fallible::Store(result, statements, value) => {
                let result = self.result(result, depth, true);
                let value = self.result(value, depth + 1, is_typed);
                let block = self.block(statements, &value, depth);
                let start = format!("{{\n let mut r: Result<i64, i64> = {result};\n");
                block.replacen("{\n", &start, 1)
            }
            Fallible::Stored => "r".to_owned(),
            Fallible::Convert(conversion, value) => self.convert(*conversion, value, depth),
            Fallible::Leave(jump) => self.expression(jump, depth),
            Fallible::Let(binding, value, statements, end) => {
                let end = || self.end(end, depth + 1, is_typed);
                let text = self.bind(binding, value, statements, depth + 1, end);
                format!("{{\n{text}{}}}", "    ".repeat(depth))
            }
            Fallible::Local(id, access) => self.local(*id, *access),
            Fallible::Borrow(id) => {
                let binding = self.binding(*id);
                let borrow = match binding.declaration {
                    Declaration::Borrowed => "",
                    _ => "&",
                };
                format!("{borrow}{}", spell(&binding, false))
            }
            Fallible::Swap(id, value) => {
                let value = self.result(value, depth, false);
                let name = spell(&self.binding(*id), false);
                format!("{{ let value = {value}; core::mem::replace(&mut {name}, value) }}")
            }
        }
    }

    fn convert(&self, conversion: Conversion, value: &Fallible, depth: usize) -> String {
        if matches!(conversion, Conversion::Macro | Conversion::Braces) {
            let renderer = Self {
                is_argument: true,
                ..*self
            };
            let value = renderer.result(value, depth, false);
            return match conversion {
                Conversion::Braces => format!("identity! {{ {value} }}"),
                _ => format!("identity!({value})"),
            };
        }
        let value = self.operand(value, depth);
        let check = "if v % 2 == 0 { Ok(v) } else { Err(v) }";
        match conversion {
            Conversion::Map => format!("{value}.map(|v| v + 1)"),
            Conversion::MapErr => format!("{value}.map_err(|v| v + 1)"),
            Conversion::Inspect => format!("{value}.inspect(|_| ())"),
            Conversion::AndThen => format!("{value}.and_then(|v| {check})"),
            Conversion::OrElse => format!("{value}.or_else(|v| {check})"),
            Conversion::Same | Conversion::Macro | Conversion::Braces => format!("same({value})"),
            Conversion::Flip => format!("flip({value})"),
            Conversion::Hijack => format!("(&{value}).map(|v| v + 1)"),
        }
    }

    /// Writes a result as an operand, whose type is not known from the context.
    fn operand(&self, expression: &Fallible, depth: usize) -> String {
        let text = self.result(expression, depth, false);
        match expression {
            Fallible::Match(..)
            | Fallible::If(..)
            | Fallible::Block(..)
            | Fallible::Early(..)
            | Fallible::Store(..)
            | Fallible::Let(..)
            | Fallible::Swap(..)
            | Fallible::Convert(Conversion::Braces, _)
            | Fallible::Construct(Spelled::Swapped | Spelled::SwappedLate, ..) => {
                format!("({text})")
            }
            _ => text,
        }
    }

    /// Writes a `match` for a result.
    fn arms<T>(
        &self,
        value: &Fallible,
        arms: &[Arm<T>],
        depth: usize,
        write: &dyn Fn(&T) -> String,
    ) -> String {
        let mut text = format!("match {} {{ ", self.operand(value, depth));
        for Arm {
            condition,
            pattern,
            guard,
            body,
        } in arms
        {
            if let Some(condition) = condition {
                let _ = write!(text, "#[{}] ", CONDITIONS[*condition].0);
            }
            text.push_str(&self::pattern(*pattern, value));
            if let Some(guard) = guard {
                let _ = write!(text, " if n({}) > 0", self.expression(guard, depth));
            }
            let _ = write!(text, " => {}, ", write(body));
        }
        text + "}"
    }

    /// Passes a function to another one that awaits it.
    fn pass(&self, function: usize) -> String {
        match self.form {
            Form::Plain => self.function(function),
            _ => format!("pass{function}({})", self.function(function)),
        }
    }

    fn condition(&self, condition: &Condition, depth: usize) -> String {
        match condition {
            Condition::Decide => "env.oracle().decide()".to_owned(),
            Condition::Known(value) => value.to_string(),
            Condition::Positive(value) => format!("n({}) > 0", self.expression(value, depth)),
            Condition::Let(value) => {
                format!("let Some(_) = positive({})", self.expression(value, depth))
            }
            Condition::Matches(pattern, value) => {
                let pattern = self::pattern(*pattern, value);
                format!("let {pattern} = {}", self.operand(value, depth))
            }
            Condition::Succeeds(value) => format!("{}.is_ok()", self.receiver(value, depth)),
            Condition::Fails(value) => format!("{}.is_err()", self.receiver(value, depth)),
            Condition::Test(is_absolute, pattern, value) => {
                let path = if *is_absolute { "::core::" } else { "" };
                let pattern = self::pattern(*pattern, value);
                format!("{path}matches!({}, {pattern})", self.operand(value, depth))
            }
            Condition::Guarded(pattern, value, guard) => {
                let pattern = self::pattern(*pattern, value);
                let (value, guard) = (self.operand(value, depth), self.condition(guard, depth));
                format!("matches!({value}, {pattern} if {guard})")
            }
            Condition::Not(condition) => format!("!({})", self.condition(condition, depth)),
            Condition::And(left, right) => format!(
                "{} && {}",
                self.within_chain(left, depth),
                self.within_chain(right, depth),
            ),
            Condition::Or(left, right) => format!(
                "{} || {}",
                self.condition(left, depth),
                self.condition(right, depth),
            ),
        }
    }

    /// Writes a condition as an operand of `&&`, which cannot always be in parentheses.
    fn within_chain(&self, condition: &Condition, depth: usize) -> String {
        let text = self.condition(condition, depth);
        match condition {
            Condition::Or(..) => format!("({text})"),
            _ => text,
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
        let environment = (self.form == Form::Plain).then_some("env");
        self::call(self.program, function, environment)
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

/// Writes the name of a variant of `Result`.
fn variant(spelled: Spelled, is_success: bool) -> String {
    let name = if is_success { "Ok" } else { "Err" };
    match spelled {
        Spelled::Short | Spelled::Function | Spelled::Swapped | Spelled::SwappedLate => {
            name.to_owned()
        }
        Spelled::Enum => format!("Result::{name}"),
        Spelled::Core => format!("core::result::Result::{name}"),
        Spelled::Std => format!("::std::result::Result::{name}"),
        Spelled::Alias => format!("Numbers::{name}"),
        Spelled::Renamed if is_success => "Good".to_owned(),
        Spelled::Renamed => "Bad".to_owned(),
    }
}

/// The names of the first variables for results.
const NAMES: [&str; 6] = ["first", "second", "third", "fourth", "fifth", "sixth"];

/// Lets a macro write a function if any name in it is an argument of the macro.
fn by_a_macro(function: usize, text: String) -> String {
    let is_argument = |name: &&&str| text.contains(&format!("${name}"));
    let names: Vec<_> = NAMES.iter().filter(is_argument).copied().collect();
    if names.is_empty() {
        return text;
    }
    let parameters = names.iter().map(|name| format!("${name}:ident"));
    let parameters = parameters.collect::<Vec<_>>().join(" ");
    let arguments = names.join(" ");
    format!(
        "macro_rules! make{function} {{ ({parameters}) => {{\n{text}}} }}\n\
         make{function}!({arguments});\n"
    )
}

/// Writes the name of a variable for a result.
fn spell(binding: &Binding, is_raw: bool) -> String {
    let prefix = match binding.is_argument {
        true => "$",
        false if is_raw => "r#",
        false => "",
    };
    match NAMES.get(usize::from(binding.name)) {
        Some(name) => format!("{prefix}{name}"),
        None => format!("{prefix}result{}", binding.name),
    }
}

/// Writes a pattern for this value, which can be a reference.
fn pattern(pattern: Pattern, value: &Fallible) -> String {
    let text = value_pattern(pattern);
    match value {
        Fallible::Borrow(_) => format!("&({text})"),
        _ => text,
    }
}

fn value_pattern(pattern: Pattern) -> String {
    match pattern {
        Pattern::Variant(spelled, is_success, part, has_name) => {
            let name = if has_name { "mut r @ " } else { "" };
            let part = match part {
                Part::Any => "_",
                Part::Bound => "v",
                Part::Few => "0..=2",
                Part::Constant => "one",
            };
            format!("{name}{}({part})", variant(spelled, is_success))
        }
        Pattern::Either => "Ok(v) | Err(v)".to_owned(),
        Pattern::Any => "_".to_owned(),
        Pattern::Name => "mut r".to_owned(),
    }
}

/// Writes a range, and what has to precede the loop.
fn range(range: Range) -> (String, String) {
    let Range {
        start,
        end,
        is_inclusive,
        spelling,
    } = range;
    let dots = if is_inclusive { "..=" } else { ".." };
    let plain = format!("{start}{dots}{end}");
    let text = match spelling {
        Spelling::Literal => plain,
        Spelling::Suffix => {
            let types = if start < 0 || end < 0 {
                ["i8", "i32", "i64", "isize"]
            } else {
                ["u8", "usize", "u32", "i64"]
            };
            let ty = types[usize::from(start.unsigned_abs() + end.unsigned_abs()) % types.len()];
            format!("{start}_{ty}{dots}{end}_{ty}")
        }
        Spelling::Arithmetic => {
            let write = |value: i8| match value {
                0.. => format!("({value} * 3 + 4 - {})", value * 2 + 4),
                _ => format!("-({} / 2)", value.unsigned_abs() * 2),
            };
            format!("({}{dots}{})", write(start), write(end))
        }
        Spelling::Constant => {
            let definition = format!("const END: i64 = {end}; ");
            return (definition, format!("{start}{dots}END"));
        }
        Spelling::Path => format!("{start}{dots}limits::P{} - 3", end + 3),
        Spelling::Array => {
            let last = i64::from(end) - i64::from(!is_inclusive);
            let values: Vec<_> = (start.into()..=last)
                .map(|value| value.to_string())
                .collect();
            if values.is_empty() {
                "[0_i64; 0]".to_owned()
            } else {
                format!("[{}]", values.join(", "))
            }
        }
        Spelling::Reversed => format!("({plain}).rev()"),
        Spelling::Variable => {
            let definition = format!("let end = {end}_i64; ");
            return (definition, format!("{start}{dots}end"));
        }
        Spelling::Dependent => format!("{start}{dots}i"),
    };
    (String::new(), text)
}

fn call_of(operation: Operation) -> &'static str {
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
