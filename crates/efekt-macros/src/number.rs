//! Parses how often something occurs, as in `2 * items.len().min(10) + 1`.
//!
//! The macro calculates with literals. As soon as a constant such as `LIMIT` is a part of a number, only the compiler
//! knows the value, so the [`Value`] remains a calculation, which becomes a type.

mod factor;

use proc_macro2::{Literal, Span, TokenStream};
use quote::{ToTokens, format_ident, quote, quote_spanned};
use syn::ext::IdentExt;
use syn::parse::{Parse, ParseStream};
use syn::spanned::Spanned;
use syn::{BinOp, Error, Expr, ExprMethodCall, ExprPath, Ident, Lit, LitInt};

pub use self::factor::Factor;
use crate::{names, tokens};

/// A number that can depend on the lengths of parameters, and on constants.
#[derive(Clone)]
pub struct Number {
    value: Value,
    pub span: Span,
}

#[derive(Clone)]
enum Value {
    Known(Total),
    Constant(Constant),
    /// The compiler has to calculate this, because at least one of the two contains a constant.
    Calculation(Operation, Box<[Self; 2]>),
}

/// A number in which all factors are known.
///
/// Equal numbers have the same parts, however they are written: each length is listed once, and only if
/// it counts.
#[derive(Clone, Default)]
pub struct Total {
    pub constant: u64,
    lengths: Vec<Length>,
}

/// How often the length of a parameter counts.
#[derive(Clone)]
struct Length {
    parameter: Ident,
    factor: Factor,
}

/// The name of a constant in a contract.
#[derive(Clone)]
pub struct Constant {
    pub path: ExprPath,
    /// The position among the constants of the contract.
    pub index: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Operation {
    Add,
    Multiply,
    /// `min`
    Limit,
    /// `saturating_sub`
    Reduce,
}

/// What a length is in terms of another one, which can be any number: the sum of a number and of what each element
/// counts.
pub struct Assumed {
    pub constant: u64,
    pub factor: Factor,
}

/// The types for everything in a number that has a name.
#[derive(Clone, Copy)]
pub struct Names<'a> {
    /// The types for all lengths that can occur.
    pub symbols: &'a [(Ident, TokenStream)],
    /// Whether the constants have types of their own, see [`Constant::declaration`]. Only a signature has no place
    /// for these.
    pub has_constants: bool,
}

const EXPECTED: &str = "expected a number, `items.len()` for a parameter `items: &[T]`, a constant, or a \
                        calculation with them, as in `2 * items.len().min(LIMIT) + 1`";

const TOO_LARGE: &str = "this number is too large";

impl Total {
    fn of(constant: u64) -> Self {
        Self {
            constant,
            lengths: Vec::new(),
        }
    }

    fn add(mut self, other: &Self) -> Option<Self> {
        self.constant = self.constant.checked_add(other.constant)?;
        for Length { parameter, factor } in &other.lengths {
            let mut lengths = self.lengths.iter_mut();
            match lengths.find(|length| is_same(&length.parameter, parameter)) {
                Some(length) => length.factor = length.factor.add(factor)?,
                None => self.lengths.push(Length {
                    parameter: parameter.clone(),
                    factor: factor.clone(),
                }),
            }
        }
        Some(self)
    }

    fn multiply(mut self, number: u64) -> Option<Self> {
        self.constant = self.constant.checked_mul(number)?;
        for length in &mut self.lengths {
            length.factor = length.factor.multiply(number)?;
        }
        Some(self.without_zeros())
    }

    /// The same number if it is at most `number`, and `number` otherwise.
    ///
    /// Returns nothing if the sum of several lengths would have to be limited, because nobody knows which of them
    /// has the elements that are too many.
    fn limit(mut self, number: u64) -> Option<Self> {
        let Some(rest) = number.checked_sub(self.constant) else {
            return Some(Self::of(number));
        };
        match &mut *self.lengths {
            [] => {}
            [length] => length.factor = length.factor.limit(rest),
            _ => return None,
        }
        Some(self.without_zeros())
    }

    /// The same number without `number`, or 0 if it is less than that. The same restriction applies.
    fn reduce(mut self, number: u64) -> Option<Self> {
        let rest = number.saturating_sub(self.constant);
        self.constant = self.constant.saturating_sub(number);
        match &mut *self.lengths {
            [length] => length.factor = length.factor.reduce(rest),
            lengths if lengths.is_empty() || rest == 0 => {}
            _ => return None,
        }
        Some(self.without_zeros())
    }

    fn without_zeros(mut self) -> Self {
        self.lengths.retain(|length| !length.factor.is_zero());
        self
    }

    fn factor(&self, parameter: &Ident) -> Factor {
        let mut lengths = self.lengths.iter();
        let length = lengths.find(|length| is_same(&length.parameter, parameter));
        length.map_or(Factor::ZERO, |length| length.factor.clone())
    }

    /// Whether this number is at most another one, whatever the lengths are.
    fn is_at_most(&self, other: &Self) -> bool {
        let excess = self.lengths.iter().try_fold(0, |sum: u128, length| {
            let excess = length.factor.excess(&other.factor(&length.parameter))?;
            sum.checked_add(excess)
        });
        let sum = excess.and_then(|excess| excess.checked_add(self.constant.into()));
        sum.is_some_and(|sum| sum <= other.constant.into())
    }

    /// Lengths that do not count anymore remain, because their names tell the user which case this is.
    fn assume(&self, assume: &dyn Fn(&Ident) -> Assumed) -> Option<Self> {
        let mut total = Self::of(self.constant);
        for Length { parameter, factor } in &self.lengths {
            let length = assume(parameter);
            let (constant, rest) = factor.cut(length.constant)?;
            total.constant = total.constant.checked_add(constant)?;
            total.lengths.push(Length {
                parameter: parameter.clone(),
                factor: rest.follow(&length.factor),
            });
        }
        Some(total)
    }

    fn to_type(&self, symbols: &[(Ident, TokenStream)], span: Span) -> TokenStream {
        let constant = digits(self.constant, span);
        if self.lengths.is_empty() {
            return constant;
        }
        let terms = terms(symbols, |parameter| self.factor(parameter), span);
        quote_spanned!(span=> ::efekt::grade::Linear<#constant, #terms>)
    }
}

/// What `min` and `saturating_sub` have to know about a number that the compiler calculates.
struct Shape<'a> {
    parameters: Vec<&'a Ident>,
    /// Whether each element counts once or never.
    is_simple: bool,
}

impl Value {
    fn known(constant: u64) -> Self {
        Self::Known(Total::of(constant))
    }

    fn shape(&self) -> Shape<'_> {
        match self {
            Self::Known(total) => Shape {
                parameters: total
                    .lengths
                    .iter()
                    .map(|length| &length.parameter)
                    .collect(),
                is_simple: total.lengths.iter().all(|length| length.factor.is_simple()),
            },
            Self::Constant(_) => Shape {
                parameters: Vec::new(),
                is_simple: true,
            },
            Self::Calculation(operation, values) => {
                let [left, right] = [values[0].shape(), values[1].shape()];
                let (mut parameters, others) = (left.parameters, right.parameters);
                let has_both = !parameters.is_empty() && !others.is_empty();
                let is_product = *operation == Operation::Multiply;
                for other in others {
                    if !parameters.iter().any(|parameter| is_same(parameter, other)) {
                        parameters.push(other);
                    }
                }
                let is_simple = left.is_simple && right.is_simple && !has_both;
                Shape {
                    is_simple: is_simple && (!is_product || parameters.is_empty()),
                    parameters,
                }
            }
        }
    }

    fn is_constant(&self) -> bool {
        self.shape().parameters.is_empty()
    }

    fn calculate(self, operation: Operation, other: Self) -> Result<Self, String> {
        let (left, right) = match (self, other) {
            (Self::Known(left), Self::Known(right)) => {
                return left.calculate(operation, right).map(Self::Known);
            }
            others => others,
        };
        let (left, right) = match operation {
            Operation::Multiply | Operation::Limit
                if left.is_constant() && !right.is_constant() =>
            {
                (right, left)
            }
            _ => (left, right),
        };
        operation.check(&left, &right)?;
        if matches!(operation, Operation::Limit | Operation::Reduce) {
            let Shape {
                parameters,
                is_simple,
            } = left.shape();
            if parameters.len() > 1 {
                return Err(operation.several());
            }
            if !is_simple {
                return Err(format!(
                    "`{0}` with a constant needs a length that counts once; write \
                     `items.len().{0}(LIMIT) * 2` instead of `(items.len() * 2).{0}(LIMIT)`",
                    operation.name(),
                ));
            }
        }
        Ok(Self::Calculation(operation, Box::new([left, right])))
    }

    fn parameters(&self) -> Vec<&Ident> {
        self.shape().parameters
    }

    fn constants(&mut self) -> Vec<&mut Constant> {
        match self {
            Self::Known(_) => Vec::new(),
            Self::Constant(constant) => vec![constant],
            Self::Calculation(_, values) => values.iter_mut().flat_map(Self::constants).collect(),
        }
    }

    fn assume(&self, assume: &dyn Fn(&Ident) -> Assumed) -> Option<Self> {
        Some(match self {
            Self::Known(total) => Self::Known(total.assume(assume)?),
            Self::Constant(constant) => Self::Constant(constant.clone()),
            Self::Calculation(operation, values) => {
                let values = [values[0].assume(assume)?, values[1].assume(assume)?];
                Self::Calculation(*operation, Box::new(values))
            }
        })
    }

    fn to_type(&self, names: Names, span: Span) -> TokenStream {
        match self {
            Self::Known(total) => total.to_type(names.symbols, span),
            Self::Constant(constant) if names.has_constants => constant.name().into_token_stream(),
            Self::Constant(constant) => constant.to_type(),
            Self::Calculation(operation, values) => {
                let [left, right] =
                    [&values[0], &values[1]].map(|value| value.to_type(names, span));
                let name = match operation {
                    Operation::Add => "Sum",
                    Operation::Multiply => "Product",
                    Operation::Limit => "Limited",
                    Operation::Reduce => "Reduced",
                };
                let name = Ident::new(name, span);
                quote_spanned!(span=> ::efekt::__private::#name<#left, #right>)
            }
        }
    }
}

impl Total {
    fn calculate(self, operation: Operation, other: Self) -> Result<Self, String> {
        let has_length = |total: &Self| !total.lengths.is_empty();
        let (left, right) = match operation {
            Operation::Multiply | Operation::Limit if !has_length(&self) => (other, self),
            _ => (self, other),
        };
        let values = [Value::Known(left), Value::Known(right)];
        operation.check(&values[0], &values[1])?;
        let [Value::Known(left), Value::Known(right)] = values else {
            unreachable!("both are known");
        };
        match operation {
            Operation::Add => left.add(&right).ok_or_else(|| TOO_LARGE.to_owned()),
            Operation::Multiply => {
                let product = left.multiply(right.constant);
                product.ok_or_else(|| TOO_LARGE.to_owned())
            }
            Operation::Limit => left
                .limit(right.constant)
                .ok_or_else(|| operation.several()),
            Operation::Reduce => left
                .reduce(right.constant)
                .ok_or_else(|| operation.several()),
        }
    }
}

impl Operation {
    const fn name(self) -> &'static str {
        match self {
            Self::Add => "+",
            Self::Multiply => "*",
            Self::Limit => "min",
            Self::Reduce => "saturating_sub",
        }
    }

    fn several(self) -> String {
        format!(
            "`{0}` of a sum of several lengths is not supported; apply `{0}` to each of them",
            self.name()
        )
    }

    /// Requires that the second number depends on no length, unless this is a sum.
    fn check(self, left: &Value, right: &Value) -> Result<(), String> {
        if self == Self::Add || right.is_constant() {
            return Ok(());
        }
        let message = match self {
            Self::Multiply => {
                "the product of two lengths is not supported; use `unlimited`, or `at_least` with a number that \
                 has no such product"
            }
            Self::Reduce if left.is_constant() => {
                "a length cannot be subtracted, because the number would be less for more elements; subtract a \
                 number from the length, as in `items.len().saturating_sub(5)`"
            }
            _ => {
                "two lengths cannot be compared with each other; use a number or a constant, as in \
                 `items.len().min(10)`"
            }
        };
        Err(message.to_owned())
    }
}

impl Constant {
    /// The name of the type that stands for the value within the function.
    pub fn name(&self) -> Ident {
        names::variable(&format!("constant{}", self.index), Span::call_site())
    }

    /// Declares this type.
    ///
    /// It has to be outside of the block of the user, where something else can have the name of the constant. In the
    /// signature, and for everybody who reads it, the name has the meaning that it has here.
    pub fn declaration(&self) -> TokenStream {
        let (name, ty) = (self.name(), self.to_type());
        quote!(#[allow(non_camel_case_types, dead_code)] type #name = #ty;)
    }

    fn to_type(&self) -> TokenStream {
        digits_of(&self.path, "declared")
    }
}

/// The value of an expression that the compiler can evaluate, as a type. `function` returns one of the digits.
pub fn digits_of(value: &impl ToTokens, function: &str) -> TokenStream {
    let tokens = value.to_token_stream();
    let span = tokens.clone().into_iter().next();
    let span = span.map_or_else(Span::call_site, |token| token.span());
    let span = span.resolved_at(Span::call_site());
    let function = format_ident!("{function}", span = span);
    let positions = 0..DIGITS;
    quote_spanned! {span=>
        ::efekt::__private::Digits<
            #({ ::efekt::__private::#function(#tokens, #positions) },)*
        >
    }
}

/// The number of digits that `efekt::__private::Digits` takes.
const DIGITS: u32 = 10;

impl Number {
    pub fn constant(constant: u64, span: Span) -> Self {
        Self {
            value: Value::known(constant),
            span,
        }
    }

    fn of(expression: &Expr) -> syn::Result<Value> {
        let unsupported = |message: &str| Err(Error::new_spanned(expression, message));
        match expression {
            Expr::Group(group) if group.attrs.is_empty() => Self::of(&group.expr),
            Expr::Paren(parentheses) if parentheses.attrs.is_empty() => Self::of(&parentheses.expr),
            Expr::Lit(literal) if literal.attrs.is_empty() => match &literal.lit {
                Lit::Int(literal) => Self::literal(literal),
                _ => unsupported(EXPECTED),
            },
            Expr::Binary(operation) if operation.attrs.is_empty() => {
                let (left, right) = (Self::of(&operation.left)?, Self::of(&operation.right)?);
                let result = match operation.op {
                    BinOp::Add(_) => left.calculate(Operation::Add, right),
                    BinOp::Mul(_) => left.calculate(Operation::Multiply, right),
                    BinOp::Sub(_) => {
                        let message = "`-` is not supported in a number of occurrences, because a length can be \
                                       less than that; use `saturating_sub`, as in \
                                       `items.len().saturating_sub(5)`";
                        return Err(Error::new_spanned(operation.op, message));
                    }
                    _ => {
                        let message = format!(
                            "`{}` is not supported in a number of occurrences; only `+`, `*`, `min` and \
                             `saturating_sub` are",
                            operation.op.to_token_stream(),
                        );
                        return Err(Error::new_spanned(operation.op, message));
                    }
                };
                result.map_err(|message| Error::new_spanned(expression, message))
            }
            Expr::MethodCall(call) if call.attrs.is_empty() => Self::method(call),
            Expr::Path(path) if path.attrs.is_empty() && path.qself.is_none() => {
                let segments = &path.path.segments;
                if segments.first().is_some_and(|first| first.ident == "Self") {
                    return unsupported(
                        "`Self` has no meaning here; write the name of the type, as in `Settings::LIMIT`",
                    );
                }
                Ok(Value::Constant(Constant {
                    path: path.clone(),
                    index: 0,
                }))
            }
            _ => unsupported(EXPECTED),
        }
    }

    fn method(call: &ExprMethodCall) -> syn::Result<Value> {
        let operation = match &*call.method.to_string() {
            "min" => Operation::Limit,
            "saturating_sub" => Operation::Reduce,
            _ => return Self::length(call),
        };
        let mut arguments = call.args.iter();
        let (Some(argument), None, None) = (arguments.next(), arguments.next(), &call.turbofish)
        else {
            let message = format!(
                "expected one number, as in `items.len().{}(10)`",
                operation.name()
            );
            return Err(Error::new_spanned(call, message));
        };
        let (receiver, argument) = (Self::of(&call.receiver)?, Self::of(argument)?);
        let result = receiver.calculate(operation, argument);
        result.map_err(|message| Error::new_spanned(call, message))
    }

    /// `items.len()`
    fn length(call: &ExprMethodCall) -> syn::Result<Value> {
        match length_of(call) {
            Some(Expr::Path(path)) if path.path.get_ident().is_some() => {
                let parameter = path.path.require_ident()?.clone();
                Ok(Value::Known(Total {
                    constant: 0,
                    lengths: vec![Length {
                        parameter,
                        factor: Factor::ONCE,
                    }],
                }))
            }
            Some(receiver) => Err(Error::new_spanned(
                receiver,
                "only the length of a parameter is supported, as in `items.len()`",
            )),
            None => Err(Error::new_spanned(
                &call.method,
                "the only methods that a number of occurrences can contain are `len()` of a slice, `min` and \
                 `saturating_sub`",
            )),
        }
    }

    fn literal(literal: &LitInt) -> syn::Result<Value> {
        if !literal.suffix().is_empty() {
            return Err(Error::new(
                literal.span(),
                "expected an integer literal without a suffix",
            ));
        }
        let value = literal
            .base10_parse()
            .map_err(|_| Error::new(literal.span(), TOO_LARGE))?;
        Ok(Value::known(value))
    }

    /// The parameters whose lengths the number depends on.
    pub fn parameters(&self) -> Vec<&Ident> {
        self.value.parameters()
    }

    pub const fn has_constants(&self) -> bool {
        !matches!(self.value, Value::Known(_))
    }

    /// The constants that the number depends on.
    pub fn constants(&mut self) -> Vec<&mut Constant> {
        self.value.constants()
    }

    /// Whether this number is at most another one, whatever the lengths are. Nobody knows that for constants.
    pub fn is_at_most(&self, other: &Self) -> Option<bool> {
        match (&self.value, &other.value) {
            (Value::Known(total), Value::Known(other)) => Some(total.is_at_most(other)),
            _ => None,
        }
    }

    /// The same number if each length is what `assume` says.
    ///
    /// Returns nothing if a number is too large.
    pub fn assume(&self, assume: &dyn Fn(&Ident) -> Assumed) -> Option<Self> {
        Some(Self {
            value: self.value.assume(assume)?,
            span: self.span,
        })
    }

    /// Returns the number as a type.
    pub fn to_type(&self, names: Names) -> TokenStream {
        let span = self.span.resolved_at(Span::call_site());
        self.value.to_type(names, span)
    }
}

/// Whether two names are the same, however they are written.
pub fn is_same(name: &Ident, other: &Ident) -> bool {
    name.unraw() == other.unraw()
}

/// Lists how often each length counts, as a type.
pub fn terms(
    symbols: &[(Ident, TokenStream)],
    factor: impl Fn(&Ident) -> Factor,
    span: Span,
) -> TokenStream {
    let rest = TokenStream::new();
    let terms = symbols.iter().rfold(rest, |rest, (parameter, symbol)| {
        let factor = factor(parameter).to_type(span);
        let separator = (!rest.is_empty()).then(|| quote_spanned!(span=> ,));
        quote_spanned!(span=> ::efekt::grade::Each<#symbol, #factor #separator #rest>)
    });
    if terms.is_empty() { quote!(()) } else { terms }
}

/// The value whose length a call of `len` returns.
pub fn length_of(call: &ExprMethodCall) -> Option<&Expr> {
    receiver_of(call, "len")
}

/// The value of which a method without arguments is called, if the method has this name.
pub fn receiver_of<'a>(call: &'a ExprMethodCall, method: &str) -> Option<&'a Expr> {
    let is_plain = call.attrs.is_empty() && call.turbofish.is_none() && call.args.is_empty();
    (is_plain && call.method == method).then_some(&*call.receiver)
}

impl Parse for Number {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let expression: Expr = input.parse()?;
        Ok(Self {
            value: Self::of(&expression)?,
            span: expression.span(),
        })
    }
}

/// Returns a number as a type, such as `Times<2, Times<1>>` for 12.
pub fn digits(value: u64, span: Span) -> TokenStream {
    let digits = value.to_string();
    let mut number = Vec::new();
    for (index, digit) in digits.bytes().rev().enumerate() {
        if index > 0 {
            number.push(tokens::punct(',', span));
        }
        tokens::path(&mut number, &["efekt", "grade", "Times"], span);
        number.push(tokens::punct('<', span));
        number.push(Literal::u8_unsuffixed(digit - b'0').into());
    }
    number.extend(digits.bytes().map(|_| tokens::punct('>', span)));
    number.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::environment::compact;

    fn number(expression: TokenStream) -> syn::Result<Number> {
        syn::parse2(expression)
    }

    fn rendered(expression: TokenStream) -> String {
        let symbols = ["items", "orders"].map(|name| {
            let name = Ident::new(name, Span::call_site());
            (name.clone(), name.to_token_stream())
        });
        let number = number(expression).expect("a number");
        let names = Names {
            symbols: &symbols,
            has_constants: true,
        };
        let number = compact(number.to_type(names));
        number
            .replace("::efekt::grade::", "")
            .replace("::efekt::__private::", "")
    }

    #[test]
    fn equal_numbers_have_the_same_type() {
        let groups: [(&[TokenStream], &str); 6] = [
            (
                &[
                    quote!(items.len() * 2),
                    quote!(2 * items.len()),
                    quote!(items.len() + items.len()),
                    quote!((items.len()) * (1 + 1)),
                    quote!(r#items.len() * 2 + 0),
                    quote!(items.len() * 2 + orders.len() * 0),
                ],
                "Linear<Times<0>,Each<items,Times<2>,Each<orders,Times<0>>>>",
            ),
            (
                &[
                    quote!(items.len() + 2 + 3),
                    quote!(5 + items.len()),
                    quote!(2 + items.len() + 3),
                ],
                "Linear<Times<5>,Each<items,Times<1>,Each<orders,Times<0>>>>",
            ),
            (
                &[
                    quote!(2 * (items.len() + 3 * orders.len() + 1)),
                    quote!(orders.len() * 6 + items.len() * 2 + 2),
                ],
                "Linear<Times<2>,Each<items,Times<2>,Each<orders,Times<6>>>>",
            ),
            (&[quote!(items.len() * 0), quote!(0)], "Times<0>"),
            (&[quote!(2 * 3 + 6), quote!(12)], "Times<2,Times<1>>"),
            (
                &[quote!(items.len() * 1_000_000)],
                "Linear<Times<0>,Each<items,Times<0,Times<0,Times<0,Times<0,Times<0,Times<0,Times<1>>>>>>>,\
                 Each<orders,Times<0>>>>",
            ),
        ];
        for (expressions, expected) in groups {
            for expression in expressions {
                assert_eq!(rendered(expression.clone()), expected, "{expression}");
            }
        }
    }

    #[test]
    fn equal_windows_have_the_same_type() {
        let until =
            "Linear<Times<0>,Each<items,First<Times<5>,Times<1>,Times<0>>,Each<orders,Times<0>>>>";
        let groups: [(&[TokenStream], &str); 7] = [
            (
                &[
                    quote!(items.len().min(5)),
                    quote!(5.min(items.len())),
                    quote!(items.len().min(9).min(5)),
                    quote!((items.len() * 1).min(2 + 3)),
                    quote!(items.len().min(5) * 1 + items.len().min(0)),
                ],
                until,
            ),
            (
                &[
                    quote!(items.len()),
                    quote!(items.len().saturating_sub(0)),
                    quote!(items.len().min(7) + items.len().saturating_sub(7)),
                ],
                "Linear<Times<0>,Each<items,Times<1>,Each<orders,Times<0>>>>",
            ),
            (
                &[
                    quote!(items.len().min(8).saturating_sub(3)),
                    quote!(items.len().saturating_sub(3).min(5)),
                    quote!(items.len().saturating_sub(1).saturating_sub(2).min(5)),
                ],
                "Linear<Times<0>,Each<items,First<Times<3>,Times<0>,First<Times<5>,Times<1>,Times<0>>>,\
                 Each<orders,Times<0>>>>",
            ),
            (
                &[
                    quote!((items.len() * 2).min(5)),
                    quote!((1 + items.len() * 2).min(6).saturating_sub(1)),
                ],
                "Linear<Times<0>,Each<items,First<Times<2>,Times<2>,First<Times<1>,Times<1>,Times<0>>>,\
                 Each<orders,Times<0>>>>",
            ),
            (
                &[
                    quote!(items.len().min(5) * 2),
                    quote!(items.len().min(5) + items.len().min(5)),
                ],
                "Linear<Times<0>,Each<items,First<Times<5>,Times<2>,Times<0>>,Each<orders,Times<0>>>>",
            ),
            (
                &[
                    quote!(items.len().min(5).saturating_sub(5)),
                    quote!(items.len().min(0)),
                    quote!(3.saturating_sub(4)),
                ],
                "Times<0>",
            ),
            (
                &[quote!((items.len() + 9).min(4)), quote!(4.min(6))],
                "Times<4>",
            ),
        ];
        for (expressions, expected) in groups {
            for expression in expressions {
                assert_eq!(rendered(expression.clone()), expected, "{expression}");
            }
        }
    }

    #[test]
    fn the_compiler_calculates_with_constants() {
        let items = "Linear<Times<0>,Each<items,Times<1>,Each<orders,Times<0>>>>";
        let constant = "__efekt_constant0";
        for (expression, expected) in [
            (quote!(LIMIT), constant.to_owned()),
            (
                quote!(items.len().min(LIMIT)),
                format!("Limited<{items},{constant}>"),
            ),
            (
                quote!(LIMIT.min(items.len())),
                format!("Limited<{items},{constant}>"),
            ),
            (
                quote!(items.len().saturating_sub(LIMIT).min(1 + 2) * 2),
                format!("Product<Limited<Reduced<{items},{constant}>,Times<3>>,Times<2>>"),
            ),
            (
                quote!(LIMIT * 2 + 1),
                format!("Sum<Product<{constant},Times<2>>,Times<1>>"),
            ),
        ] {
            assert_eq!(rendered(expression.clone()), expected, "{expression}");
        }
    }

    #[test]
    fn numbers_are_compared_for_all_lengths() {
        let is_at_most = |left, right| {
            let [left, right] = [left, right].map(|side| number(side).expect("a number"));
            left.is_at_most(&right).expect("no constants")
        };
        assert!(is_at_most(quote!(items.len().min(10)), quote!(10)));
        assert!(is_at_most(quote!(items.len().min(10)), quote!(items.len())));
        assert!(is_at_most(
            quote!(items.len().saturating_sub(2)),
            quote!(items.len())
        ));
        assert!(is_at_most(
            quote!(items.len().min(10) + orders.len().min(5)),
            quote!(15)
        ));
        assert!(!is_at_most(quote!(items.len().min(10)), quote!(9)));
        assert!(!is_at_most(
            quote!(items.len()),
            quote!(items.len().min(10))
        ));
        assert!(!is_at_most(
            quote!(items.len().min(10)),
            quote!(orders.len().min(10))
        ));
        assert!(is_at_most(quote!(items.len()), quote!(items.len() + 1)));
        assert!(is_at_most(quote!(items.len()), quote!(2 * items.len())));
        assert!(is_at_most(quote!(0), quote!(items.len())));
        assert!(!is_at_most(quote!(1), quote!(items.len())));
        assert!(!is_at_most(quote!(items.len() + 1), quote!(items.len())));
        assert!(!is_at_most(quote!(items.len()), quote!(orders.len())));
        assert!(!is_at_most(quote!(items.len()), quote!(9)));
    }

    #[test]
    fn unsupported_numbers_are_explained() {
        for (expression, expected) in [
            (quote!(-1), EXPECTED),
            (quote!(1.0), EXPECTED),
            (quote!(count(items)), EXPECTED),
            (quote!(items.len() as u64), EXPECTED),
            (
                quote!(items.len() - 1),
                "`-` is not supported in a number of occurrences, because a length can be less than that; use \
                 `saturating_sub`, as in `items.len().saturating_sub(5)`",
            ),
            (
                quote!(items.len() / 2),
                "`/` is not supported in a number of occurrences; only `+`, `*`, `min` and `saturating_sub` are",
            ),
            (
                quote!(items.len().min(orders.len())),
                "two lengths cannot be compared with each other; use a number or a constant, as in \
                 `items.len().min(10)`",
            ),
            (
                quote!(10.saturating_sub(items.len())),
                "a length cannot be subtracted, because the number would be less for more elements; subtract a \
                 number from the length, as in `items.len().saturating_sub(5)`",
            ),
            (
                quote!((items.len() + orders.len()).min(10)),
                "`min` of a sum of several lengths is not supported; apply `min` to each of them",
            ),
            (
                quote!((items.len() + orders.len()).saturating_sub(LIMIT)),
                "`saturating_sub` of a sum of several lengths is not supported; apply `saturating_sub` to each of \
                 them",
            ),
            (
                quote!((items.len() * 2).min(LIMIT)),
                "`min` with a constant needs a length that counts once; write `items.len().min(LIMIT) * 2` instead \
                 of `(items.len() * 2).min(LIMIT)`",
            ),
            (
                quote!(items.len().min()),
                "expected one number, as in `items.len().min(10)`",
            ),
            (
                quote!(Self::LIMIT),
                "`Self` has no meaning here; write the name of the type, as in `Settings::LIMIT`",
            ),
            (
                quote!(items.len() * orders.len()),
                "the product of two lengths is not supported; use `unlimited`, or `at_least` with a number \
                 that has no such product",
            ),
            (
                quote!(items.iter().len()),
                "only the length of a parameter is supported, as in `items.len()`",
            ),
            (
                quote!(items.count()),
                "the only methods that a number of occurrences can contain are `len()` of a slice, `min` and \
                 `saturating_sub`",
            ),
            (
                quote!(items.len(1)),
                "the only methods that a number of occurrences can contain are `len()` of a slice, `min` and \
                 `saturating_sub`",
            ),
            (quote!(1u8), "expected an integer literal without a suffix"),
            (quote!(18446744073709551616), "this number is too large"),
            (quote!(18446744073709551615 + 1), "this number is too large"),
            (
                quote!(items.len() * 18446744073709551615 * 2),
                "this number is too large",
            ),
        ] {
            let error = number(expression.clone()).err().expect("unsupported");
            assert_eq!(error.to_string(), expected, "{expression}");
        }
    }
}
