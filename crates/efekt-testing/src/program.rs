//! Effectful programs, and how to generate them.
//!
//! The generator builds only programs that the compiler accepts without a contract, so nothing has to
//! be filtered. Its first choice is always the simplest one, which is what Hegel shrinks towards.

mod locals;

use hegel::{TestCase, generators as gs};

use self::locals::Variable;
pub use self::locals::{TOPICS, Topic};

/// The number of labels.
pub const LABELS: usize = 4;

/// The names of the labels.
pub const LABEL_NAMES: [&str; LABELS] = ["Read", "Write", "Network", "Email"];

/// A call of a service method.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operation {
    /// Reads once, and can fail.
    Read,
    /// Writes once, and can fail.
    Write,
    /// Uses the network once, and can fail.
    Fetch,
    /// Sends one email.
    Send,
    /// Reads twice and writes once, and can fail.
    Synchronize,
    /// Reads once or not at all.
    Cached,
    /// Has no effects.
    Flush,
}

/// Every operation, the simplest one first.
pub const OPERATIONS: [Operation; 7] = [
    Operation::Read,
    Operation::Write,
    Operation::Fetch,
    Operation::Send,
    Operation::Synchronize,
    Operation::Cached,
    Operation::Flush,
];

/// What happens with an error.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handling {
    /// `?`
    Propagate,
    /// `.unwrap_or(0)`
    Ignore,
}

/// How an effect that is awaited is built from others.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Combination {
    /// `first.map(..)`
    Map,
    /// `first.map_err(..)`
    MapErr,
    /// `first.and_then(second)`
    AndThen,
    /// `first.or_else(second)`
    OrElse,
    /// `first.zip(second)`
    Zip,
}

/// Every combination, the simplest one first.
pub const COMBINATIONS: [Combination; 5] = [
    Combination::Map,
    Combination::MapErr,
    Combination::AndThen,
    Combination::OrElse,
    Combination::Zip,
];

/// An expression that evaluates two operands from left to right.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[expect(missing_docs, reason = "the names say it")]
pub enum Pair {
    Binary,
    Function,
    Method,
    Tuple,
    Array,
    Struct,
    Range,
    Index,
    Comparison,
}

/// Every expression with two operands.
pub const PAIRS: [Pair; 9] = [
    Pair::Binary,
    Pair::Function,
    Pair::Method,
    Pair::Tuple,
    Pair::Array,
    Pair::Struct,
    Pair::Range,
    Pair::Index,
    Pair::Comparison,
];

/// What a compound assignment changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    /// An element of an array, by a primitive operator.
    Primitive,
    /// An element of a type that implements `IndexMut`, by a primitive operator.
    Indexed,
    /// An element of an array, by an operator that a type implements.
    Overloaded,
}

/// An expression that evaluates one operand, which is also its value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[expect(missing_docs, reason = "the names say it")]
pub enum Wrapper {
    Parentheses,
    Negation,
    Cast,
    Reference,
    Field,
    Element,
    Repetition,
    Propagation,
    Condition,
    Binding,
    MacroArgument,
}

/// Every wrapper, the simplest one first.
pub const WRAPPERS: [Wrapper; 11] = [
    Wrapper::Parentheses,
    Wrapper::Negation,
    Wrapper::Cast,
    Wrapper::Reference,
    Wrapper::Field,
    Wrapper::Element,
    Wrapper::Repetition,
    Wrapper::Propagation,
    Wrapper::Condition,
    Wrapper::Binding,
    Wrapper::MacroArgument,
];

/// Attributes that decide whether a statement exists, and whether it does.
pub const CONDITIONS: [(&str, bool); 4] = [
    ("cfg(all())", true),
    ("cfg(any())", false),
    ("r#cfg(any())", false),
    ("cfg_attr(all(), cfg(any()))", false),
];

/// What a macro does whose call does not show it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hidden {
    /// Returns 7.
    Return,
    /// Returns the error 7 with `?`.
    Propagate,
    /// Ends the innermost loop. The flag tells whether the loop has a value.
    Break(bool),
    /// Reads, and ignores an error.
    Read,
}

/// The compound assignment operators, without the `=`.
pub const OPERATORS: [&str; 10] = ["+", "-", "*", "/", "%", "^", "&", "|", "<<", ">>"];

/// The name of a label. Two scopes can have the same one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Label {
    /// Which name it is.
    pub name: u8,
    /// Whether it is written as a raw identifier.
    pub is_raw: bool,
}

/// How a range is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spelling {
    /// `1..4`
    Literal,
    /// `1_usize..4_usize`
    Suffix,
    /// `(1 * 2 - 1)..(4 * 2 - 4)`
    Arithmetic,
    /// `1..END`, with a constant that a block around the loop defines.
    Constant,
    /// `limits::P1..(limits::P5 - 1)`, or with literals where no constant is needed.
    Path,
    /// `[1, 2, 3]`
    Array,
    /// `(1..4).rev()`
    Reversed,
    /// `1..end`, with a variable.
    Variable,
    /// `1..i`, with the variable of the loop around this one.
    Dependent,
}

/// Every spelling, the simplest one first.
pub const SPELLINGS: [Spelling; 9] = [
    Spelling::Literal,
    Spelling::Suffix,
    Spelling::Arithmetic,
    Spelling::Constant,
    Spelling::Path,
    Spelling::Array,
    Spelling::Reversed,
    Spelling::Variable,
    Spelling::Dependent,
];

/// The values that a `for` goes through.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Range {
    /// The first value.
    pub start: i8,
    /// The value after the last one, or the last one itself. It can be less than the first one.
    pub end: i8,
    /// Whether the range is written with `..=`.
    pub is_inclusive: bool,
    /// How it is written.
    pub spelling: Spelling,
}

/// How a variant of `Result` is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spelled {
    /// `Ok`
    Short,
    /// `Result::Ok`
    Enum,
    /// `core::result::Result::Ok`
    Core,
    /// `::std::result::Result::Ok`
    Std,
    /// `Numbers::Ok`, with an alias for `Result<i64, i64>`.
    Alias,
    /// `Good`, which another module exports.
    Renamed,
    /// `success`, a function. This cannot be a pattern.
    Function,
    /// `Err`, where an import gives both variants the name of the other one. This cannot be a pattern.
    Swapped,
    /// The same, after a statement that contains this name and that `#[cfg]` removes.
    SwappedLate,
}

/// Every spelling of a variant, the simplest one first.
pub const SPELLED: [Spelled; 9] = [
    Spelled::Short,
    Spelled::Enum,
    Spelled::Core,
    Spelled::Std,
    Spelled::Alias,
    Spelled::Renamed,
    Spelled::Function,
    Spelled::Swapped,
    Spelled::SwappedLate,
];

/// The number of [`SPELLED`] variants that can be patterns.
pub const PATTERNS: usize = 6;

/// What a pattern does with the value in a `Result`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// `_`
    Any,
    /// `v`, which is then the [`Expression::Bound`] value.
    Bound,
    /// `0..=2`
    Few,
    /// `one`, which looks like a variable, but is a constant with the value 1.
    Constant,
}

/// A pattern for a `Result`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pattern {
    /// A variant. The first flag tells whether it is `Ok`, and the second one whether `r` is a name for
    /// the whole value.
    Variant(Spelled, bool, Part, bool),
    /// `Ok(v) | Err(v)`
    Either,
    /// `_`
    Any,
    /// `r`, which is then the [`Fallible::Stored`] result.
    Name,
}

/// An arm of a `match`, which can have a guard.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Arm<T> {
    /// An attribute from [`CONDITIONS`], which decides whether the arm exists.
    pub condition: Option<usize>,
    /// The pattern.
    pub pattern: Pattern,
    /// An expression that has to be greater than zero.
    pub guard: Option<Expression>,
    /// The value.
    pub body: T,
}

/// A change of a `Result`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Conversion {
    /// `.map(|v| v + 1)`
    Map,
    /// `.map_err(|v| v + 1)`
    MapErr,
    /// `.inspect(|_| ())`
    Inspect,
    /// `.and_then(..)`, with a closure that fails for odd values.
    AndThen,
    /// `.or_else(..)`, with a closure that fails for odd errors.
    OrElse,
    /// `same(..)`, a function that returns its argument.
    Same,
    /// `flip(..)`, a function that turns a success into an error and the other way around.
    Flip,
    /// `(&..).map(|v| v + 1)`. A trait for references has a method with this name, which comes before
    /// that of `Result`, and which turns a success into an error and the other way around.
    Hijack,
    /// `identity!(..)`
    Macro,
    /// `identity! { .. }`, which is a statement if it is the last part of a block.
    Braces,
}

/// Every conversion, the simplest one first.
pub const CONVERSIONS: [Conversion; 10] = [
    Conversion::Map,
    Conversion::MapErr,
    Conversion::Inspect,
    Conversion::AndThen,
    Conversion::OrElse,
    Conversion::Same,
    Conversion::Flip,
    Conversion::Macro,
    Conversion::Braces,
    Conversion::Hijack,
];

/// How a statement introduces a variable for a result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Declaration {
    /// `let name = ..;`
    Plain,
    /// `let name: Result<i64, i64> = ..;`
    Typed,
    /// `let name = &..;`
    Borrowed,
    /// `let mut name = ..;`
    Mutable,
    /// `let name: Result<i64, i64>; name = ..;`
    Late,
    /// `let (name, _) = (.., 0);`
    Tuple,
    /// `match .. { name => .. }`
    Arm,
    /// `match .. { mut name => .. }`. The generator does not create it.
    MutableArm,
    /// `if let name = .. { .. } else { unreachable!() }`
    Condition,
}

/// A variable for a result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Binding {
    /// What identifies the variable. The interpreter knows no names.
    pub id: usize,
    /// Which name it has. Several variables can have the same one, even in the same block.
    pub name: u8,
    /// Whether the name is an argument of the macro that writes the function.
    ///
    /// Then it is another one than the same name in the macro itself.
    pub is_argument: bool,
    /// Whether the name is written as a raw identifier where the variable is introduced.
    pub is_raw: bool,
    /// How it is introduced.
    pub declaration: Declaration,
    /// Whether the statement belongs to the block around it, instead of a block of its own.
    pub is_flat: bool,
    /// An attribute from [`CONDITIONS`] of another variable with the same name, which directly follows
    /// and has the other outcome.
    pub flipped: Option<usize>,
}

/// How an expression refers to a variable for a result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    /// `name`
    Plain,
    /// `r#name`
    Raw,
    /// `(name)`
    Parentheses,
    /// `{ name }`
    Block,
    /// `*&name`
    Dereference,
    /// `(|| name)()`
    Closure,
    /// `(name, 0).0`
    Tuple,
}

/// How a statement changes a variable for a result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Setting {
    /// `name = ..;`
    Assignment,
    /// `(name, _) = (.., 0);`
    Pattern,
    /// `*&mut name = ..;`
    Reference,
    /// `(|| name = ..)();`
    Closure,
    /// `assign!(name, ..);`
    Macro,
}

/// An expression whose value is a `Result`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fallible {
    /// Awaits an operation.
    Operate(Operation),
    /// Awaits an earlier function.
    Call(usize),
    /// Awaits a combination of two earlier functions.
    Combine(Combination, usize, usize),
    /// Passes an earlier function to one that awaits its argument.
    Pass(usize),
    /// `Ok(..)` if the flag is set, and `Err(..)` otherwise.
    Construct(Spelled, bool, Box<Expression>),
    /// `match`
    Match(Box<Self>, Vec<Arm<Self>>),
    /// `if`
    If(Box<Condition>, Box<Self>, Box<Self>),
    /// Statements and a value.
    Block(Vec<Expression>, Box<Self>),
    /// `'early: { if .. { break 'early ..; } .. }`
    Early(Box<Condition>, Box<Self>, Box<Self>),
    /// `let mut r = ..;`, statements and a value.
    Store(Box<Self>, Vec<Expression>, Box<Self>),
    /// `r`, the innermost result with this name.
    Stored,
    /// A change of a result.
    Convert(Conversion, Box<Self>),
    /// An expression that never has a value.
    Leave(Box<Expression>),
    /// `let name = ..;`, statements and a value.
    Let(Binding, Box<Self>, Vec<Expression>, Box<Self>),
    /// The variable with this identity.
    Local(usize, Access),
    /// `&name`, which only a pattern can use.
    Borrow(usize),
    /// `mem::replace(&mut name, ..)`
    Swap(usize, Box<Self>),
}

impl Fallible {
    /// The numbers in this expression.
    pub fn parts(&mut self) -> Vec<&mut Expression> {
        match self {
            Self::Operate(_)
            | Self::Call(_)
            | Self::Combine(..)
            | Self::Pass(_)
            | Self::Stored
            | Self::Local(..)
            | Self::Borrow(_) => Vec::new(),
            Self::Construct(_, _, value) | Self::Leave(value) => vec![value],
            Self::Match(value, arms) => {
                let mut parts = value.parts();
                for Arm { guard, body, .. } in arms {
                    parts.extend(guard);
                    parts.extend(body.parts());
                }
                parts
            }
            Self::If(condition, then, otherwise) | Self::Early(condition, then, otherwise) => {
                let parts = condition.parts().into_iter();
                parts.chain(then.parts()).chain(otherwise.parts()).collect()
            }
            Self::Block(statements, value) => statements.iter_mut().chain(value.parts()).collect(),
            Self::Store(result, statements, value) | Self::Let(_, result, statements, value) => {
                let parts = result.parts().into_iter();
                parts.chain(statements).chain(value.parts()).collect()
            }
            Self::Convert(_, value) | Self::Swap(_, value) => value.parts(),
        }
    }

    /// The results that are parts of this one, without the results in its numbers.
    fn inner(&mut self) -> Vec<&mut Self> {
        match self {
            Self::Operate(_)
            | Self::Call(_)
            | Self::Combine(..)
            | Self::Pass(_)
            | Self::Construct(..)
            | Self::Leave(_)
            | Self::Stored
            | Self::Local(..)
            | Self::Borrow(_) => Vec::new(),
            Self::Match(value, arms) => {
                let arms = arms.iter_mut().map(|arm| &mut arm.body);
                [&mut **value].into_iter().chain(arms).collect()
            }
            Self::If(condition, then, otherwise) | Self::Early(condition, then, otherwise) => {
                let branches = [&mut **then, &mut **otherwise];
                condition.inner().into_iter().chain(branches).collect()
            }
            Self::Block(_, value) | Self::Convert(_, value) | Self::Swap(_, value) => vec![value],
            Self::Store(result, _, value) | Self::Let(_, result, _, value) => vec![result, value],
        }
    }

    /// Applies a function to the results that are parts of this one, their parts and so on, and to
    /// itself. The results in its numbers are left out.
    pub fn visit(&mut self, visitor: &mut impl FnMut(&mut Self)) {
        for part in self.inner() {
            part.visit(visitor);
        }
        visitor(self);
    }

    /// The results in this expression, and itself.
    fn results(&self) -> Vec<&Self> {
        let mut results = vec![self];
        match self {
            Self::Match(value, arms) => {
                results.extend(value.results());
                results.extend(arms.iter().flat_map(|arm| arm.body.results()));
            }
            Self::If(condition, then, otherwise) | Self::Early(condition, then, otherwise) => {
                results.extend(condition.results());
                results.extend(then.results());
                results.extend(otherwise.results());
            }
            Self::Block(_, value) | Self::Convert(_, value) | Self::Swap(_, value) => {
                results.extend(value.results());
            }
            Self::Store(result, _, value) | Self::Let(_, result, _, value) => {
                results.extend(result.results());
                results.extend(value.results());
            }
            _ => {}
        }
        results
    }
}

/// What an `if` or a `while` depends on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Condition {
    /// A decision of the environment.
    Decide,
    /// `true` or `false`.
    Known(bool),
    /// Whether an expression is greater than zero.
    Positive(Expression),
    /// `let Some(_) = ..`, for the same question. This cannot appear within `!` and `||`.
    Let(Expression),
    /// `let Ok(_) = ..`, or another pattern without a name. This cannot appear within `!` and `||`.
    Matches(Pattern, Fallible),
    /// `.is_ok()`
    Succeeds(Fallible),
    /// `.is_err()`
    Fails(Fallible),
    /// `matches!(..)`, with the path of the macro if the flag is set.
    Test(bool, Pattern, Fallible),
    /// `matches!(.., .. if ..)`. The generator does not create it.
    Guarded(Pattern, Fallible, Box<Self>),
    /// `!`
    Not(Box<Self>),
    /// `&&`
    And(Box<Self>, Box<Self>),
    /// `||`
    Or(Box<Self>, Box<Self>),
}

impl Condition {
    /// The expressions in this condition.
    pub fn parts(&mut self) -> Vec<&mut Expression> {
        match self {
            Self::Decide | Self::Known(_) => Vec::new(),
            Self::Positive(value) | Self::Let(value) => vec![value],
            Self::Matches(_, value)
            | Self::Succeeds(value)
            | Self::Fails(value)
            | Self::Test(_, _, value) => value.parts(),
            Self::Guarded(_, value, guard) => {
                value.parts().into_iter().chain(guard.parts()).collect()
            }
            Self::Not(condition) => condition.parts(),
            Self::And(left, right) | Self::Or(left, right) => {
                left.parts().into_iter().chain(right.parts()).collect()
            }
        }
    }

    fn inner(&mut self) -> Vec<&mut Fallible> {
        match self {
            Self::Decide | Self::Known(_) | Self::Positive(_) | Self::Let(_) => Vec::new(),
            Self::Matches(_, value)
            | Self::Succeeds(value)
            | Self::Fails(value)
            | Self::Test(_, _, value) => vec![value],
            Self::Guarded(_, value, guard) => [value].into_iter().chain(guard.inner()).collect(),
            Self::Not(condition) => condition.inner(),
            Self::And(left, right) | Self::Or(left, right) => {
                left.inner().into_iter().chain(right.inner()).collect()
            }
        }
    }

    fn results(&self) -> Vec<&Fallible> {
        match self {
            Self::Decide | Self::Known(_) | Self::Positive(_) | Self::Let(_) => Vec::new(),
            Self::Matches(_, value)
            | Self::Succeeds(value)
            | Self::Fails(value)
            | Self::Test(_, _, value) => value.results(),
            Self::Guarded(_, value, guard) => {
                value.results().into_iter().chain(guard.results()).collect()
            }
            Self::Not(condition) => condition.results(),
            Self::And(left, right) | Self::Or(left, right) => {
                left.results().into_iter().chain(right.results()).collect()
            }
        }
    }
}

/// An expression whose value is a number.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Expression {
    /// A literal.
    Number(u8),
    /// A decision of the environment.
    Decide,
    /// Awaits an operation.
    Operate(Operation, Handling),
    /// Creates an operation and drops it.
    Discard(Operation),
    /// Awaits an earlier function.
    Call(usize, Handling),
    /// Awaits a combination of two earlier functions.
    Combine(Combination, usize, usize, Handling),
    /// `if`, with a decision of the environment as the condition.
    If(Box<Self>, Box<Self>),
    /// `&&` if the flag is set, and `||` otherwise.
    Lazy(bool, Box<Self>, Box<Self>),
    /// `if let Some(..) = .. && ..`
    LetChain(Box<Self>, Box<Self>, Box<Self>),
    /// `match` with three arms and the guard of the second one.
    Match(Box<Self>, Box<Self>, Box<[Self; 3]>),
    /// `let Some(..) = .. else { return .. }`
    LetElse(Box<Self>, Box<Self>),
    /// Statements and a value.
    Block(Option<Label>, Vec<Self>, Box<Self>),
    /// `loop`, which ends if the environment decides so.
    Loop(Option<Label>, Vec<Self>),
    /// `while`, with a decision of the environment and an expression as the condition.
    While(Option<Label>, Box<Self>, Vec<Self>),
    /// `for`, with a constant number of iterations.
    For(Option<Label>, u8, Vec<Self>),
    /// `break`, from the innermost loop if there is no label.
    Break(Option<Label>, Option<Box<Self>>),
    /// `continue`, in the innermost loop if there is no label.
    Continue(Option<Label>),
    /// `return Ok(..)` if the flag is set, and `return Err(..)` otherwise.
    Return(bool, Box<Self>),
    /// `panic!()`
    Panic,
    /// A call of a macro.
    Hidden(Hidden),
    /// One operand.
    Wrap(Wrapper, Box<Self>),
    /// An expression in a statement with an attribute from [`CONDITIONS`].
    Conditional(usize, Box<Self>),
    /// Two operands.
    Pair(Pair, Box<Self>, Box<Self>),
    /// `a[..] = ..`
    Assign(Box<Self>, Box<Self>),
    /// `a[..] += ..`, with an index into [`OPERATORS`].
    Compound(usize, Target, Box<Self>, Box<Self>),
    /// `for i in ..`
    Range(Option<Label>, Range, Vec<Self>),
    /// The variable of the innermost [`Range`](Self::Range).
    Variable,
    /// `if` with any condition.
    Branch(Box<Condition>, Box<Self>, Box<Self>),
    /// `while` with any condition, and then a decision of the environment.
    Repeat(Option<Label>, Box<Condition>, Vec<Self>),
    /// `loop` that ends with a `break`. If the flag is set, the environment decides whether it does.
    Until(Option<Label>, bool, Vec<Self>, Box<Self>),
    /// Passes an earlier function to one that awaits its argument.
    Pass(usize, Handling),
    /// `?`, after a result.
    Propagate(Box<Fallible>),
    /// `.unwrap_or(0)`, after a result.
    Ignore(Box<Fallible>),
    /// `return`, with a result.
    Exit(Box<Fallible>),
    /// `match`, with a result.
    Judge(Box<Fallible>, Vec<Arm<Self>>),
    /// `let Ok(v) = .. else { return .. }`, or another variant.
    Require(Spelled, bool, Part, Box<Fallible>, Box<Fallible>),
    /// `r = ..`, for the innermost result with this name.
    Replace(Box<Fallible>),
    /// `v`, the value that the innermost pattern with this name binds.
    Bound,
    /// `let name = ..;`, statements and a value.
    Let(Binding, Box<Fallible>, Vec<Self>, Box<Self>),
    /// Changes the variable with this identity.
    Set(usize, Setting, Box<Fallible>),
}

impl Expression {
    /// The parts of this expression.
    pub fn parts(&mut self) -> Vec<&mut Self> {
        match self {
            Self::Number(_)
            | Self::Decide
            | Self::Operate(..)
            | Self::Discard(_)
            | Self::Call(..)
            | Self::Combine(..)
            | Self::Continue(_)
            | Self::Panic
            | Self::Hidden(_)
            | Self::Variable
            | Self::Bound
            | Self::Pass(..) => Vec::new(),
            Self::Propagate(value)
            | Self::Ignore(value)
            | Self::Exit(value)
            | Self::Replace(value)
            | Self::Set(_, _, value) => value.parts(),
            Self::Let(_, result, statements, value) => {
                let parts = result.parts().into_iter().chain(statements);
                parts.chain([&mut **value]).collect()
            }
            Self::Judge(value, arms) => {
                let mut parts = value.parts();
                for Arm { guard, body, .. } in arms {
                    parts.extend(guard);
                    parts.push(body);
                }
                parts
            }
            Self::Require(_, _, _, value, alternative) => {
                let parts = value.parts().into_iter();
                parts.chain(alternative.parts()).collect()
            }
            Self::If(first, second)
            | Self::Lazy(_, first, second)
            | Self::LetElse(first, second)
            | Self::Pair(_, first, second)
            | Self::Assign(first, second)
            | Self::Compound(_, _, first, second) => vec![first, second],
            Self::LetChain(first, second, third) => vec![first, second, third],
            Self::Match(value, guard, arms) => {
                let parts = [&mut **value, &mut **guard].into_iter();
                parts.chain(arms.iter_mut()).collect()
            }
            Self::Block(_, statements, value)
            | Self::While(_, value, statements)
            | Self::Until(_, _, statements, value) => {
                let value = [&mut **value].into_iter();
                value.chain(statements).collect()
            }
            Self::Loop(_, statements)
            | Self::For(_, _, statements)
            | Self::Range(_, _, statements) => statements.iter_mut().collect(),
            Self::Branch(condition, then, otherwise) => {
                let branches = [&mut **then, &mut **otherwise];
                condition.parts().into_iter().chain(branches).collect()
            }
            Self::Repeat(_, condition, statements) => {
                condition.parts().into_iter().chain(statements).collect()
            }
            Self::Break(_, value) => value.iter_mut().map(|value| &mut **value).collect(),
            Self::Return(_, value) | Self::Wrap(_, value) | Self::Conditional(_, value) => {
                vec![value]
            }
        }
    }

    /// Applies a function to the parts of this expression, their parts and so on, and to itself.
    pub fn visit(&mut self, visitor: &mut impl FnMut(&mut Self)) {
        for part in self.parts() {
            part.visit(visitor);
        }
        visitor(self);
    }

    /// The results that belong directly to this expression.
    pub fn inner(&mut self) -> Vec<&mut Fallible> {
        match self {
            Self::Propagate(value)
            | Self::Ignore(value)
            | Self::Exit(value)
            | Self::Replace(value)
            | Self::Set(_, _, value)
            | Self::Let(_, value, ..)
            | Self::Judge(value, _) => vec![value],
            Self::Require(_, _, _, value, alternative) => vec![value, alternative],
            Self::Branch(condition, ..) | Self::Repeat(_, condition, _) => condition.inner(),
            _ => Vec::new(),
        }
    }

    /// The results that belong to this expression, but not to one of its parts.
    fn results(&self) -> Vec<&Fallible> {
        match self {
            Self::Propagate(value)
            | Self::Ignore(value)
            | Self::Exit(value)
            | Self::Replace(value)
            | Self::Set(_, _, value)
            | Self::Let(_, value, ..)
            | Self::Judge(value, _) => value.results(),
            Self::Require(_, _, _, value, alternative) => {
                let results = value.results().into_iter();
                results.chain(alternative.results()).collect()
            }
            Self::Branch(condition, ..) | Self::Repeat(_, condition, _) => condition.results(),
            _ => Vec::new(),
        }
    }
}

/// What a function receives. The value is always zero.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Parameters {
    /// Nothing.
    None,
    /// `T: Into<i64>`
    Generic,
    /// Two references with different lifetimes.
    Borrowed,
    /// An array with a generic length.
    Array,
}

/// Every kind of parameters, the simplest one first.
pub const PARAMETERS: [Parameters; 4] = [
    Parameters::None,
    Parameters::Generic,
    Parameters::Borrowed,
    Parameters::Array,
];

/// A list of functions, each of which can call those before it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Program {
    /// The bodies of the functions. The last one is where the program starts.
    pub functions: Vec<Vec<Expression>>,
    /// What the functions return. The others return the total of their statements.
    pub results: Vec<Option<Fallible>>,
    /// What the functions receive. The others receive nothing.
    pub parameters: Vec<Parameters>,
    /// Whether the functions list their services and effects in reverse.
    pub is_reversed: bool,
}

impl Program {
    /// What a function receives.
    #[must_use]
    pub fn parameters(&self, function: usize) -> Parameters {
        let parameters = self.parameters.get(function);
        parameters.copied().unwrap_or(Parameters::None)
    }

    /// What a function returns, unless that is the total of its statements.
    #[must_use]
    pub fn result(&self, function: usize) -> Option<&Fallible> {
        self.results.get(function)?.as_ref()
    }

    /// Applies a function to all expressions.
    pub fn visit(&mut self, visitor: &mut impl FnMut(&mut Expression)) {
        for statement in self.functions.iter_mut().flatten() {
            statement.visit(visitor);
        }
        for result in self.results.iter_mut().flatten() {
            for part in result.parts() {
                part.visit(visitor);
            }
        }
    }

    /// Applies a function to all results.
    pub fn visit_results(&mut self, visitor: &mut impl FnMut(&mut Fallible)) {
        self.visit(&mut |expression| {
            for result in expression.inner() {
                result.visit(visitor);
            }
        });
        for result in self.results.iter_mut().flatten() {
            result.visit(visitor);
        }
    }

    /// Every result in the program.
    #[must_use]
    pub fn all_results(&self) -> Vec<Fallible> {
        let returned = self.results.iter().flatten();
        let mut results: Vec<_> = returned.flat_map(Fallible::results).cloned().collect();
        self.clone().visit(&mut |expression| {
            results.extend(expression.results().into_iter().cloned());
        });
        results
    }

    /// The labels of all operations, including those that never run.
    #[must_use]
    pub fn labels(&self) -> Vec<usize> {
        let mut is_used = [false; LABELS];
        let mut add = |operation: Operation| {
            let labels: &[usize] = match operation {
                Operation::Read | Operation::Cached => &[0],
                Operation::Write => &[1],
                Operation::Fetch => &[2],
                Operation::Send => &[3],
                Operation::Synchronize => &[0, 1],
                Operation::Flush => &[],
            };
            for label in labels {
                is_used[*label] = true;
            }
        };
        self.clone().visit(&mut |expression| match expression {
            Expression::Operate(operation, _) => add(*operation),
            Expression::Hidden(Hidden::Read) => add(Operation::Read),
            _ => {}
        });
        for result in self.all_results() {
            if let Fallible::Operate(operation) = result {
                add(operation);
            }
        }
        (0..LABELS).filter(|label| is_used[*label]).collect()
    }
}

/// A scope that a `break` can leave.
#[derive(Clone, Copy)]
struct Scope {
    label: Option<Label>,
    kind: Kind,
    /// Whether a `break` needs a label. This applies to blocks and to the condition of a `while`.
    needs_label: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Block,
    Loop,
    /// A loop that has no value.
    Iteration,
    /// A loop that ends only within its body, so that a `continue` could keep it from ending.
    Endless,
    /// The condition of a loop that has no value. A `continue` could keep the loop from ending.
    Condition,
}

impl Kind {
    /// Whether a `break` has a value.
    fn has_value(self) -> bool {
        !matches!(self, Self::Iteration | Self::Condition)
    }

    /// Whether a `continue` has to depend on a decision.
    fn needs_decision(self) -> bool {
        matches!(self, Self::Endless | Self::Condition)
    }
}

/// Which expressions a program can contain.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dialect {
    /// Those of the first version of the generator, which draws the same programs forever. This shows
    /// how the compiler changes.
    Original,
    /// The same, with all loops, conditions and parameters.
    Extended,
    /// The same, with expressions that have a `Result` as their value. A function can return any of
    /// them.
    Outcomes,
    /// The same, with variables for results.
    Locals(Topic),
}

impl Dialect {
    /// Whether most contracts depend on the outcome.
    #[must_use]
    pub fn has_outcomes(self) -> bool {
        matches!(self, Self::Outcomes | Self::Locals(_))
    }
}

/// Where an expression appears.
#[derive(Clone)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each of them allows one kind of expression"
)]
struct Context {
    /// The number of functions that can be called.
    functions: usize,
    scopes: Vec<Scope>,
    /// How deeply expressions can still nest.
    depth: u8,
    /// Whether almost every expression matters for the effects. Loops are rare then, because the
    /// compiler did not count their iterations, and rejected most of the contracts for that reason.
    is_focused: bool,
    dialect: Dialect,
    /// Whether there is a [`Expression::Range`] around the expression.
    has_variable: bool,
    /// Whether a pattern around the expression binds a value.
    has_value: bool,
    /// Whether there is a stored result.
    has_result: bool,
    /// The variables for results.
    locals: Vec<Variable>,
}

impl Context {
    fn within(&self, label: Option<Label>, kind: Kind) -> Self {
        let mut inner = self.clone();
        inner.scopes.push(Scope {
            label,
            kind,
            needs_label: kind == Kind::Block,
        });
        inner
    }

    /// The condition of a `while`, in which its label is already visible.
    fn condition(&self, label: Option<Label>, kind: Kind) -> Self {
        let mut inner = self.clone();
        inner.scopes.push(Scope {
            label,
            kind,
            needs_label: true,
        });
        inner
    }

    /// Every way to refer to a scope in this position, with the kind of the scope.
    fn targets(&self) -> Vec<(Option<Label>, Kind)> {
        let mut targets = Vec::new();
        for (index, scope) in self.scopes.iter().enumerate().rev() {
            let is_innermost = index + 1 == self.scopes.len();
            if is_innermost && !scope.needs_label {
                targets.push((None, scope.kind));
            }
            let Some(label) = scope.label else { continue };
            let is_hidden = self.scopes[index + 1..]
                .iter()
                .any(|inner| inner.label.is_some_and(|inner| inner.name == label.name));
            if !is_hidden {
                for is_raw in [false, true] {
                    let name = label.name;
                    targets.push((Some(Label { name, is_raw }), scope.kind));
                }
            }
        }
        targets
    }
}

/// Generates a program.
///
/// Half of the programs are small and full of jumps. Larger ones are often rejected for several
/// reasons, which would hide that one of them is missing.
#[must_use]
pub fn draw(tc: &TestCase, dialect: Dialect, largest: usize, depth: u8) -> Program {
    let is_focused = !flag(tc);
    let helpers = if is_focused {
        number(tc, 3) / 3
    } else {
        number(tc, 2)
    };
    let functions = (0..=helpers).map(|functions| {
        let context = Context {
            functions,
            scopes: Vec::new(),
            depth: if is_focused { 2 } else { depth },
            is_focused,
            dialect,
            has_variable: false,
            has_value: false,
            has_result: false,
            locals: Vec::new(),
        };
        if let Dialect::Locals(topic) = dialect {
            return locals::function(tc, &context, topic);
        }
        let statements = body(tc, &context, if is_focused { 2 } else { largest });
        let has_result = dialect == Dialect::Outcomes && number(tc, 3) > 0;
        (statements, has_result.then(|| fallible(tc, &context, true)))
    });
    let (functions, results): (Vec<_>, Vec<_>) = functions.unzip();
    let is_reversed = flag(tc);
    let parameters = match dialect {
        Dialect::Original => Vec::new(),
        Dialect::Extended | Dialect::Outcomes | Dialect::Locals(_) => {
            let functions = functions.iter();
            functions.map(|_| choose(tc, &PARAMETERS)).collect()
        }
    };
    Program {
        functions,
        results,
        parameters,
        is_reversed,
    }
}

fn number(tc: &TestCase, greatest: usize) -> usize {
    tc.draw_silent(gs::integers::<usize>().min_value(0).max_value(greatest))
}

fn choose<T: Copy>(tc: &TestCase, values: &[T]) -> T {
    values[number(tc, values.len() - 1)]
}

fn flag(tc: &TestCase) -> bool {
    number(tc, 1) == 1
}

fn body(tc: &TestCase, context: &Context, largest: usize) -> Vec<Expression> {
    let length = number(tc, largest);
    (0..length).map(|_| expression(tc, context)).collect()
}

fn label(tc: &TestCase) -> Option<Label> {
    match number(tc, 4) {
        0 => None,
        name => Some(Label {
            name: u8::from(name > 2),
            is_raw: name % 2 == 0,
        }),
    }
}

fn handling(tc: &TestCase) -> Handling {
    choose(tc, &[Handling::Ignore, Handling::Propagate])
}

/// Generates an expression as a unit, so that Hegel can replace it by one of its parts.
fn expression(tc: &TestCase, context: &Context) -> Expression {
    let context = context.clone();
    tc.draw_silent(hegel::compose!(|tc| { alternative(tc, &context) }))
}

fn alternative(tc: &TestCase, context: &Context) -> Expression {
    if matches!(context.dialect, Dialect::Locals(_))
        && let Some(expression) = locals::expression(tc, context)
    {
        return expression;
    }
    match context.dialect {
        Dialect::Extended if flag(tc) => extension(tc, context),
        Dialect::Outcomes | Dialect::Locals(_) => match number(tc, 4) {
            0..=2 => consumer(tc, context),
            3 => extension(tc, context),
            _ => original(tc, context),
        },
        _ => original(tc, context),
    }
}

/// Generates an expression that every dialect has.
fn original(tc: &TestCase, context: &Context) -> Expression {
    let targets = context.targets();
    let loops: Vec<_> = targets
        .iter()
        .filter(|(_, kind)| *kind != Kind::Block)
        .collect();
    let has_functions = context.functions > 0;
    let is_jump = context.is_focused && number(tc, 3) == 3;
    let choice = match (context.depth, context.is_focused) {
        _ if is_jump => 3 + number(tc, 7),
        (0, _) => number(tc, 19),
        (2, true) => 20,
        (_, true) => 10 + number(tc, 19),
        _ => number(tc, 39),
    };
    match choice {
        0 | 1 => return Expression::Number(u8::try_from(number(tc, 3)).unwrap_or_default()),
        2 => return Expression::Discard(choose(tc, &OPERATIONS)),
        3 => {
            return if flag(tc) {
                Expression::Panic
            } else {
                hidden(tc, &targets)
            };
        }
        4 | 5 => return Expression::Return(!flag(tc), Box::new(operand(tc, context))),
        6..=8 if !targets.is_empty() => {
            let (label, kind) = choose(tc, &targets);
            let value = kind.has_value().then(|| Box::new(operand(tc, context)));
            return Expression::Break(label, value);
        }
        9 | 10 if !loops.is_empty() => {
            let (label, kind) = *choose(tc, &loops);
            let jump = Expression::Continue(label);
            return if kind.needs_decision() {
                Expression::If(Box::new(jump), Box::new(Expression::Number(0)))
            } else {
                jump
            };
        }
        11 if has_functions => return combination(tc, context),
        12 | 13 if has_functions => {
            return Expression::Call(number(tc, context.functions - 1), handling(tc));
        }
        15 => return Expression::Decide,
        6..=19 => return Expression::Operate(choose(tc, &OPERATIONS), handling(tc)),
        _ => {}
    }
    let part = || Box::new(operand(tc, context));
    let is_loop_allowed = !context.is_focused || number(tc, 7) == 7;
    match number(tc, 19) {
        7..=9 if !is_loop_allowed => {
            let label = label(tc);
            let inner = context.within(label, Kind::Block);
            Expression::Block(label, Vec::new(), Box::new(operand(tc, &inner)))
        }
        0 => Expression::If(part(), part()),
        1 => Expression::Lazy(flag(tc), part(), part()),
        2 => Expression::LetChain(part(), part(), part()),
        3 => Expression::Match(part(), part(), Box::new([*part(), *part(), *part()])),
        4 => Expression::LetElse(part(), part()),
        5 | 6 => {
            let label = label(tc);
            let inner = match label {
                Some(_) => context.within(label, Kind::Block),
                None => context.clone(),
            };
            let statements = nested(tc, &inner);
            Expression::Block(label, statements, Box::new(operand(tc, &inner)))
        }
        7 => {
            let label = label(tc);
            Expression::Loop(label, nested(tc, &context.within(label, Kind::Loop)))
        }
        8 => {
            let label = label(tc);
            let condition = Box::new(operand(tc, &context.condition(label, Kind::Iteration)));
            let inner = context.within(label, Kind::Iteration);
            Expression::While(label, condition, nested(tc, &inner))
        }
        9 => {
            let label = label(tc);
            let count = u8::try_from(number(tc, 2)).unwrap_or_default();
            let inner = context.within(label, Kind::Iteration);
            Expression::For(label, count, nested(tc, &inner))
        }
        10 | 11 => Expression::Pair(choose(tc, &PAIRS), part(), part()),
        12 => Expression::Assign(part(), part()),
        13 | 14 => Expression::Wrap(choose(tc, &WRAPPERS), part()),
        15 => Expression::Conditional(number(tc, CONDITIONS.len() - 1), part()),
        _ => {
            let targets = [Target::Primitive, Target::Indexed, Target::Overloaded];
            let operator = number(tc, OPERATORS.len() - 1);
            Expression::Compound(operator, choose(tc, &targets), part(), part())
        }
    }
}

/// Generates an expression that uses a result.
fn consumer(tc: &TestCase, context: &Context) -> Expression {
    let result = |can_leave| Box::new(fallible(tc, context, can_leave));
    let part = || Box::new(operand(tc, context));
    let choice = if context.depth == 0 {
        number(tc, 6)
    } else {
        number(tc, 17)
    };
    match choice {
        5 if context.has_value => Expression::Bound,
        6 if context.has_result => Expression::Replace(result(false)),
        0..=5 => Expression::Propagate(result(false)),
        6 => Expression::Ignore(result(false)),
        7 | 8 => Expression::Exit(result(false)),
        9..=11 => {
            let value = result(false);
            Expression::Judge(value, arms(tc, context, operand))
        }
        12 => {
            let value = result(false);
            let alternative = result(false);
            let spelled = SPELLED[number(tc, PATTERNS - 1)];
            Expression::Require(spelled, !flag(tc), draw_part(tc), value, alternative)
        }
        13 | 14 => {
            let condition = outcome_condition(tc, context, true);
            Expression::Branch(Box::new(condition), part(), part())
        }
        _ => {
            let label = label(tc);
            let count = u8::try_from(1 + number(tc, 2)).unwrap_or_default();
            let inner = context.within(label, Kind::Iteration);
            Expression::For(label, count, nested(tc, &inner))
        }
    }
}

fn draw_part(tc: &TestCase) -> Part {
    if number(tc, 15) == 15 {
        return Part::Constant;
    }
    choose(tc, &[Part::Bound, Part::Any, Part::Bound, Part::Few])
}

/// Generates a condition that depends on the outcome of a result.
fn outcome_condition(tc: &TestCase, context: &Context, allows_let: bool) -> Condition {
    let value = fallible(tc, context, false);
    if !allows_let || number(tc, 3) == 3 {
        return Condition::Succeeds(value);
    }
    let part = match draw_part(tc) {
        Part::Bound => Part::Any,
        part => part,
    };
    let spelled = SPELLED[number(tc, PATTERNS - 1)];
    Condition::Matches(Pattern::Variant(spelled, !flag(tc), part, false), value)
}

/// Generates the arms of a `match` for a result, which are always exhaustive.
fn arms<T>(
    tc: &TestCase,
    context: &Context,
    body: impl Fn(&TestCase, &Context) -> T,
) -> Vec<Arm<T>> {
    let spelled = || match number(tc, 9) {
        spelled @ 0..PATTERNS => SPELLED[spelled],
        _ => Spelled::Short,
    };
    let variant =
        |is_success, part| Pattern::Variant(spelled(), is_success, part, number(tc, 7) == 7);
    let any = || choose(tc, &[Part::Bound, Part::Any]);
    let is_success = !flag(tc);
    let mut patterns = Vec::new();
    if number(tc, 3) == 3 {
        patterns.push((None, variant(!flag(tc), draw_part(tc)), flag(tc)));
    }
    let last: &[Pattern] = match number(tc, 9) {
        0..=5 => &[variant(is_success, any()), variant(!is_success, any())],
        6 | 7 => &[variant(is_success, any()), Pattern::Any],
        8 => &[variant(is_success, any()), Pattern::Name],
        _ => &[choose(tc, &[Pattern::Either, Pattern::Any, Pattern::Name])],
    };
    patterns.extend(last.iter().map(|pattern| (None, *pattern, false)));
    if number(tc, 7) == 7 {
        let condition = Some(number(tc, CONDITIONS.len() - 1));
        let index = 1 + number(tc, patterns.len() - 1);
        patterns.insert(index, (condition, variant(!flag(tc), any()), false));
    }
    let arms = patterns.into_iter().map(|(condition, pattern, has_guard)| {
        let mut inner = context.clone();
        inner.has_value |= matches!(
            pattern,
            Pattern::Variant(_, _, Part::Bound, _) | Pattern::Either
        );
        inner.has_result |= matches!(pattern, Pattern::Variant(_, _, _, true) | Pattern::Name);
        let guard = has_guard.then(|| {
            let mut inner = inner.clone();
            inner.has_result = false;
            inner.locals.iter_mut().for_each(Variable::freeze);
            if number(tc, 2) == 2 {
                operand(tc, &inner)
            } else {
                Expression::Decide
            }
        });
        Arm {
            condition,
            pattern,
            guard,
            body: body(tc, &inner),
        }
    });
    arms.collect()
}

/// Generates an expression whose value is a `Result`.
///
/// Only the last part of a branch may have no value, because the others determine the type.
fn fallible(tc: &TestCase, context: &Context, is_returned: bool) -> Fallible {
    let context = context.clone();
    tc.draw_silent(hegel::compose!(|tc| {
        result(tc, &context, is_returned, false)
    }))
}

fn result(tc: &TestCase, context: &Context, is_returned: bool, can_leave: bool) -> Fallible {
    if matches!(context.dialect, Dialect::Locals(_))
        && let Some(result) = locals::result(tc, context)
    {
        return result;
    }
    let has_functions = context.functions > 0;
    let mut inner = context.clone();
    inner.depth = inner.depth.saturating_sub(1);
    let value = || Box::new(fallible(tc, &inner, false));
    let function = || number(tc, context.functions - 1);
    let choice = match context.depth {
        0 => number(tc, 9),
        _ if is_returned => 6 + number(tc, 15),
        _ => number(tc, 21),
    };
    match choice {
        3 | 4 if has_functions => Fallible::Call(function()),
        5 if has_functions && flag(tc) => Fallible::Pass(function()),
        5 if has_functions => Fallible::Combine(choose(tc, &COMBINATIONS), function(), function()),
        6 if context.has_result => Fallible::Stored,
        7..=9 => {
            let spelled = match number(tc, 63) {
                0 => choose(tc, &[Spelled::Swapped, Spelled::SwappedLate]),
                spelled @ 1..=28 => SPELLED[(spelled - 1) / 4],
                _ => Spelled::Short,
            };
            Fallible::Construct(spelled, !flag(tc), Box::new(operand(tc, context)))
        }
        0..=9 => Fallible::Operate(choose(tc, &OPERATIONS)),
        10 | 11 if can_leave => Fallible::Leave(Box::new(leave(tc, context))),
        10..=14 => {
            let value = value();
            let is_last = std::cell::Cell::new(false);
            let arms = arms(tc, context, |tc, context| {
                let mut inner = context.clone();
                inner.depth = inner.depth.saturating_sub(1);
                result(tc, &inner, false, is_last.replace(true))
            });
            Fallible::Match(value, arms)
        }
        15 | 16 => {
            let condition = Box::new(if flag(tc) {
                outcome_condition(tc, &inner, true)
            } else {
                condition(tc, &inner, 1, true)
            });
            let then = value();
            let otherwise = Box::new(result(tc, &inner, false, true));
            Fallible::If(condition, then, otherwise)
        }
        17 if flag(tc) => {
            let inner = inner.within(None, Kind::Block);
            let value = || Box::new(fallible(tc, &inner, false));
            Fallible::Early(Box::new(condition(tc, &inner, 1, true)), value(), value())
        }
        17 => Fallible::Block(nested(tc, context), value()),
        18 | 19 => {
            let stored = value();
            let mut inner = context.clone();
            inner.has_result = true;
            let statements = nested(tc, &inner);
            inner.depth = inner.depth.saturating_sub(1);
            let last = match number(tc, 3) {
                0 | 1 => Fallible::Stored,
                _ => fallible(tc, &inner, false),
            };
            Fallible::Store(stored, statements, Box::new(last))
        }
        _ => Fallible::Convert(choose(tc, &CONVERSIONS), value()),
    }
}

/// Generates an expression that leaves a loop or the function.
fn leave(tc: &TestCase, context: &Context) -> Expression {
    let innermost = context.scopes.last();
    match (number(tc, 3), innermost) {
        (0 | 1, Some(scope)) if scope.kind == Kind::Iteration && !scope.needs_label => {
            if flag(tc) {
                Expression::Break(None, None)
            } else {
                Expression::Continue(None)
            }
        }
        (3, _) => Expression::Panic,
        _ => Expression::Exit(Box::new(fallible(tc, context, false))),
    }
}

/// Generates an expression that only [`Dialect::Extended`] has.
fn extension(tc: &TestCase, context: &Context) -> Expression {
    let part = || Box::new(operand(tc, context));
    let choice = if context.depth == 0 {
        number(tc, 1)
    } else {
        number(tc, 11)
    };
    match choice {
        1 if context.functions > 0 => {
            Expression::Pass(number(tc, context.functions - 1), handling(tc))
        }
        0 | 1 if context.has_variable => Expression::Variable,
        0 | 1 => Expression::Operate(choose(tc, &OPERATIONS), handling(tc)),
        2..=4 => Expression::Branch(Box::new(condition(tc, context, 2, true)), part(), part()),
        5 | 6 => {
            let label = label(tc);
            let condition = condition(tc, &context.condition(label, Kind::Condition), 2, true);
            let inner = context.within(label, Kind::Iteration);
            Expression::Repeat(label, Box::new(condition), nested(tc, &inner))
        }
        7 | 8 => {
            let label = label(tc);
            let inner = context.within(label, Kind::Endless);
            let statements = nested(tc, &inner);
            let value = Box::new(operand(tc, &inner));
            Expression::Until(label, flag(tc), statements, value)
        }
        _ => {
            let label = label(tc);
            let range = range(tc, context);
            let mut inner = context.within(label, Kind::Iteration);
            inner.has_variable = true;
            Expression::Range(label, range, nested(tc, &inner))
        }
    }
}

fn range(tc: &TestCase, context: &Context) -> Range {
    let bound = || i8::try_from(number(tc, 6)).unwrap_or_default();
    let end = bound() - 1;
    let start = match number(tc, 3) {
        0 | 1 => 0,
        _ => bound() - 2,
    };
    let spelling = match choose(tc, &SPELLINGS) {
        Spelling::Dependent if !context.has_variable => Spelling::Variable,
        spelling => spelling,
    };
    Range {
        start,
        end,
        is_inclusive: flag(tc),
        spelling,
    }
}

fn condition(tc: &TestCase, context: &Context, depth: u8, allows_let: bool) -> Condition {
    let part = |allows_let| Box::new(condition(tc, context, depth - 1, allows_let));
    if context.dialect.has_outcomes() && number(tc, 3) == 0 {
        return outcome_condition(tc, context, allows_let);
    }
    if matches!(context.dialect, Dialect::Locals(_))
        && let Some(condition) = locals::condition(tc, context, allows_let)
    {
        return condition;
    }
    match number(tc, if depth == 0 { 5 } else { 9 }) {
        0 => Condition::Decide,
        1 => Condition::Known(!flag(tc)),
        5 if allows_let => Condition::Let(operand(tc, context)),
        2..=5 => Condition::Positive(operand(tc, context)),
        6 => Condition::Not(part(false)),
        7 => Condition::Or(part(false), part(false)),
        _ => Condition::And(part(allows_let), part(allows_let)),
    }
}

/// A macro hides what it does, so the compiler rejects most of these programs.
fn hidden(tc: &TestCase, targets: &[(Option<Label>, Kind)]) -> Expression {
    let innermost = targets.iter().find(|(label, _)| label.is_none());
    Expression::Hidden(match (number(tc, 3), innermost) {
        (0, _) => Hidden::Return,
        (1, _) => Hidden::Propagate,
        (2, Some((_, kind))) => Hidden::Break(kind.has_value()),
        _ => Hidden::Read,
    })
}

fn combination(tc: &TestCase, context: &Context) -> Expression {
    let combination = choose(tc, &COMBINATIONS);
    let first = number(tc, context.functions - 1);
    let second = number(tc, context.functions - 1);
    Expression::Combine(combination, first, second, handling(tc))
}

/// Generates an expression within another one.
fn operand(tc: &TestCase, context: &Context) -> Expression {
    let mut inner = context.clone();
    inner.depth = inner.depth.saturating_sub(1);
    expression(tc, &inner)
}

/// Generates the statements of a block within an expression.
fn nested(tc: &TestCase, context: &Context) -> Vec<Expression> {
    let length = number(tc, 2);
    (0..length).map(|_| operand(tc, context)).collect()
}
