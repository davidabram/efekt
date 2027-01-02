//! Finds out how many elements an iterator such as `items.iter().skip(10).take(20)` visits.
//!
//! Each adapter changes the number of elements in a way that depends on nothing but the number before it and a
//! literal. So the whole chain amounts to a [`Window`]: the elements after some of them, up to a limit. Which cases
//! of the lengths that makes necessary is up to [`cases`](super::cases).
//!
//! If one of the numbers is a constant, only the compiler knows it. Then the adapters become a list of types, and
//! the compiler applies them one after the other.
//!
//! That a method has the name of an adapter does not say that it is one. The generated code therefore contains
//! evidence about the iterator at the beginning of the chain, see `efekt::__private::adapted`.

use proc_macro2::{Ident, Span, TokenStream};
use quote::quote;
use syn::{Expr, parse_quote_spanned};

use super::iterations::within_parentheses;
use super::slices::{Size, literal};
use super::without_parentheses;
use crate::number;

/// The argument of `take` or `skip`.
#[derive(Clone, Copy)]
enum Amount<'a> {
    Literal(u64),
    /// An expression that the compiler can evaluate.
    Constant(&'a Expr),
}

impl<'a> Amount<'a> {
    fn of(expression: &'a Expr, is_constant: &dyn Fn(&Expr) -> bool) -> Option<Self> {
        let constant = || is_constant(expression).then_some(Self::Constant(expression));
        literal(expression).map(Self::Literal).or_else(constant)
    }

    const fn literal(self) -> Option<u64> {
        match self {
            Self::Literal(number) => Some(number),
            Self::Constant(_) => None,
        }
    }

    fn to_type(self) -> TokenStream {
        match self {
            Self::Literal(number) => number::digits(number, Span::call_site()),
            Self::Constant(expression) => number::digits_of(expression, "decimal"),
        }
    }
}

/// A method of an iterator that returns another one.
#[derive(Clone, Copy)]
enum Adapter<'a> {
    /// `take(number)`
    Take(Amount<'a>),
    /// `skip(number)`
    Skip(Amount<'a>),
    /// `enumerate()` or `rev()`, which visit each element once as well.
    All,
    /// `filter(..)` or `filter_map(..)`, which can leave out any of them.
    Some,
}

/// The elements that a loop visits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Window {
    /// The length without the elements that are skipped, or 0 if there are not so many. Nothing if nobody knows it.
    pub size: Option<Size>,
    /// How many elements are visited at most.
    pub limit: Option<u64>,
    /// Whether some of the elements can be left out.
    pub is_partial: bool,
}

impl Window {
    /// All elements of something with this length.
    pub const fn of(size: Option<Size>) -> Self {
        Self {
            size,
            limit: None,
            is_partial: false,
        }
    }

    /// Calls a function for each length at which the number of elements begins to follow another rule.
    ///
    /// `departs` tells whether it makes a difference that there is an element at all.
    pub fn for_each_length(&self, departs: bool, found: &mut impl FnMut(usize, u64)) {
        let Some(Size::Slice { slice, skipped }) = self.size else {
            return;
        };
        if self.limit == Some(0) {
            return;
        }
        found(slice, skipped);
        if departs {
            found(slice, skipped.saturating_add(1));
        }
        if let Some(limit) = self.limit {
            found(slice, skipped.saturating_add(limit));
        }
    }

    /// The type for the number of elements, if the iterator without the adapters has this many.
    pub fn repetitions(&self, count: u64) -> TokenStream {
        let count = match self.size {
            Some(Size::Constant(size)) => self.limit.map_or(size, |limit| limit.min(size)),
            _ => count,
        };
        match repetitions(count) {
            None => quote!(::efekt::__private::Never),
            Some(count) if self.is_partial => quote!(::efekt::__private::Partly<#count>),
            Some(count) => count,
        }
    }

    /// Returns nothing if only the compiler knows how many elements there are.
    fn adapted(self, adapter: Adapter) -> Option<Self> {
        Some(match adapter {
            Adapter::Take(count) => {
                let count = count.literal()?;
                Self {
                    limit: Some(self.limit.map_or(count, |limit| limit.min(count))),
                    ..self
                }
            }
            Adapter::Skip(count) => {
                let count = count.literal()?;
                Self {
                    size: self.size.and_then(|size| size.after(count)),
                    limit: self.limit.map(|limit| limit.saturating_sub(count)),
                    ..self
                }
            }
            Adapter::All => self,
            Adapter::Some => Self {
                is_partial: true,
                ..self
            },
        })
    }
}

/// What the compiler has to find out about the adapters of a chain, as a list of types.
#[derive(Clone)]
pub struct Selection(TokenStream);

impl Selection {
    /// The type for the number of elements, if the iterator without the adapters has this many.
    pub fn repetitions(&self, count: u64) -> TokenStream {
        let (adapters, count) = (&self.0, number::digits(count, Span::call_site()));
        quote!(::efekt::__private::Adapted<#adapters, #count, ::efekt::__private::Every>)
    }

    /// The same if nothing is known about the iterator.
    pub fn limit(&self) -> TokenStream {
        let adapters = &self.0;
        quote! {
            ::efekt::__private::Adapted<
                #adapters,
                ::efekt::grade::WithoutLimit,
                ::efekt::__private::Any
            >
        }
    }

    pub fn into_type(self) -> TokenStream {
        self.0
    }
}

/// The type for a number of iterations that is at most `limit`.
pub fn limited(limit: u64) -> TokenStream {
    repetitions(limit).map_or_else(
        || quote!(::efekt::__private::Never),
        |count| quote!(::efekt::__private::Partly<#count>),
    )
}

/// The type for a number of iterations, or nothing if it is 0.
pub fn repetitions(count: u64) -> Option<TokenStream> {
    let repetitions = number::digits(count.checked_sub(1)?, Span::call_site());
    Some(quote!(::efekt::__private::Again<#repetitions>))
}

/// An iterator with adapters.
pub struct Chain<'a> {
    /// The iterator to which the first adapter applies.
    pub base: &'a Expr,
    /// The adapters in the order in which they apply, and the names of their methods.
    adapters: Vec<(Adapter<'a>, &'a Ident)>,
}

impl<'a> Chain<'a> {
    pub fn of(iterator: &'a Expr, is_constant: &dyn Fn(&Expr) -> bool) -> Self {
        let mut base = iterator;
        let mut adapters = Vec::new();
        while let Some((receiver, adapter, method)) = adapter(base, is_constant) {
            adapters.push((adapter, method));
            base = receiver;
        }
        adapters.reverse();
        Self { base, adapters }
    }

    /// Whether the iterator has no adapters.
    pub fn is_empty(&self) -> bool {
        self.adapters.is_empty()
    }

    /// Whether the chain visits every element of the iterator at its beginning once.
    pub fn is_whole(&self) -> bool {
        let mut adapters = self.adapters.iter();
        adapters.all(|(adapter, _)| matches!(adapter, Adapter::All))
    }

    /// The elements that the chain visits, if the iterator at its beginning visits these.
    ///
    /// Returns nothing if that is a [`Selection`].
    pub fn window(&self, size: Option<Size>) -> Option<Window> {
        let mut adapters = self.adapters.iter();
        adapters.try_fold(Window::of(size), |window, (adapter, _)| {
            window.adapted(*adapter)
        })
    }

    /// The adapters as types, if at least one of them has a constant.
    pub fn selection(&self) -> Option<Selection> {
        let is_constant = |amount: &Amount| amount.literal().is_none();
        let mut adapters = self.adapters.iter();
        let has_constants = adapters.any(|(adapter, _)| {
            matches!(adapter, Adapter::Take(amount) | Adapter::Skip(amount) if is_constant(amount))
        });
        let adapters = self
            .adapters
            .iter()
            .rfold(quote!(()), |rest, (adapter, _)| {
                let adapter = match adapter {
                    Adapter::Take(count) => {
                        let count = count.to_type();
                        quote!(::efekt::__private::Taking<#count>)
                    }
                    Adapter::Skip(count) => {
                        let count = count.to_type();
                        quote!(::efekt::__private::Skipping<#count>)
                    }
                    Adapter::All => return rest,
                    Adapter::Some => quote!(::efekt::__private::Choosing),
                };
                quote!((#adapter, #rest))
            });
        has_constants.then_some(Selection(adapters))
    }

    /// Whether the chain has an end, whatever the iterator at its beginning is.
    pub fn is_limited(&self) -> bool {
        let mut adapters = self.adapters.iter();
        adapters.any(|(adapter, _)| matches!(adapter, Adapter::Take(_)))
    }

    /// The greatest literal in the chain.
    pub fn literal(&self) -> u64 {
        let literals = self.adapters.iter().map(|(adapter, _)| match adapter {
            Adapter::Skip(count) | Adapter::Take(count) => count.literal().unwrap_or_default(),
            Adapter::All | Adapter::Some => 0,
        });
        literals.max().unwrap_or_default()
    }

    /// What the evidence needs, without the iterator.
    pub fn evidence(self) -> Evidence {
        let adapters = self.adapters.iter().map(|(adapter, method)| {
            let arguments = match adapter {
                Adapter::All => TokenStream::new(),
                Adapter::Take(_) | Adapter::Skip(_) => quote!(0),
                Adapter::Some if *method == "filter" => quote!(|_| false),
                Adapter::Some => quote!(|_| ::core::option::Option::Some(())),
            };
            quote!(.#method(#arguments))
        });
        Evidence {
            calls: adapters.collect(),
            count: self.adapters.len(),
        }
    }
}

/// The receiver of a call that has the form of an adapter, and the name of the method.
fn adapter<'a>(
    iterator: &'a Expr,
    is_constant: &dyn Fn(&Expr) -> bool,
) -> Option<(&'a Expr, Adapter<'a>, &'a Ident)> {
    let Expr::MethodCall(call) = within_parentheses(iterator) else {
        return None;
    };
    if !call.attrs.is_empty() || call.turbofish.is_some() {
        return None;
    }
    let mut arguments = call.args.iter();
    let argument = arguments.next();
    if arguments.next().is_some() {
        return None;
    }
    let adapter = match (&*call.method.to_string(), argument) {
        ("enumerate" | "rev", None) => Adapter::All,
        ("filter" | "filter_map", Some(_)) => Adapter::Some,
        ("skip", Some(count)) => Adapter::Skip(Amount::of(count, is_constant)?),
        ("take", Some(count)) => Adapter::Take(Amount::of(count, is_constant)?),
        _ => return None,
    };
    Some((&*call.receiver, adapter, &call.method))
}

/// What the generated code has to prove about a chain.
pub struct Evidence {
    /// Calls of the same methods.
    ///
    /// They have other arguments, because those of the user can have closures that take something with them.
    calls: TokenStream,
    count: usize,
}

impl Evidence {
    /// The iterator at the beginning of the chain, without its adapters.
    pub fn base<'a>(&self, iterator: &'a mut Expr) -> &'a mut Expr {
        let mut base = iterator;
        for _ in 0..self.count {
            while let Expr::Paren(_) | Expr::Group(_) = base {
                base = match base {
                    Expr::Paren(inner) => &mut inner.expr,
                    Expr::Group(inner) => &mut inner.expr,
                    _ => unreachable!("only these two are in the way"),
                };
            }
            let Expr::MethodCall(call) = base else {
                unreachable!("each adapter is a call of a method");
            };
            base = &mut call.receiver;
        }
        base
    }

    /// Lets a chain compile only if its methods are the adapters that they seem to be.
    pub fn require(&self, iterator: &mut Expr, span: Span) {
        if self.count == 0 {
            return;
        }
        let calls = &self.calls;
        let base = self.base(iterator);
        let iterator = without_parentheses(std::mem::replace(base, Expr::PLACEHOLDER));
        *base = parse_quote_spanned! {span=>
            ::efekt::__private::adapted(
                #iterator,
                |iterator| {
                    #[allow(unused_imports)]
                    use ::core::iter::Iterator as _;
                    iterator #calls
                },
                |iterator| {
                    #[allow(unused_imports)]
                    use ::efekt::__private::Fallback as _;
                    iterator #calls
                },
            )
        };
    }

    /// Finds out whether the methods of a chain are adapters. Only then does the slot contain the number of
    /// iterations `count`.
    pub fn record(&self, iterator: &mut Expr, count: &TokenStream, slot: &Ident, span: Span) {
        let calls = &self.calls;
        let base = self.base(iterator);
        let iterator = without_parentheses(std::mem::replace(base, Expr::PLACEHOLDER));
        *base = parse_quote_spanned! {span=>
            ::efekt::__private::limited(
                #iterator,
                |iterator| {
                    use ::efekt::__private::{Trusted as _, Untrusted as _};
                    (&iterator).__efekt_iterations::<#count>()
                },
                |iterator| {
                    #[allow(unused_imports)]
                    use ::core::iter::Iterator as _;
                    use ::efekt::__private::{Trusted as _, Untrusted as _};
                    (&iterator).__efekt_iterator() #calls
                },
                |iterator| {
                    #[allow(unused_imports)]
                    use ::efekt::__private::Fallback as _;
                    use ::efekt::__private::{Trusted as _, Untrusted as _};
                    (&iterator).__efekt_iterator() #calls
                },
                #slot,
            )
        };
    }
}

#[cfg(test)]
mod tests {
    use syn::parse_quote;

    use super::*;
    use crate::flow::iterations::Variables;

    fn is_constant(expression: &Expr) -> bool {
        Variables::default().is_constant(expression)
    }

    /// Compares how many elements a chain visits with what it says, for a slice with this length.
    #[test]
    #[expect(clippy::iter_skip_zero, reason = "a chain can skip nothing")]
    fn a_window_has_as_many_elements_as_the_iterator() {
        macro_rules! check {
            ($items:ident => $($iterator:expr),* $(,)?) => {
                $({
                    let iterator: Expr = parse_quote!($iterator);
                    let chain = Chain::of(&iterator, &is_constant);
                    for length in 0..14_usize {
                        let elements = vec![(); length];
                        let $items = &elements[..];
                        let window = chain.window(Some(Size::Constant(length as u64))).unwrap();
                        let Some(Size::Constant(size)) = window.size else {
                            unreachable!("the length is known");
                        };
                        let count = window.limit.map_or(size, |limit| limit.min(size));
                        assert_eq!(count, $iterator.count() as u64, "{length}");
                    }
                })*
            };
        }
        check!(items =>
            items.iter(),
            items.iter().take(3),
            items.iter().skip(3),
            items.iter().skip(3).take(5),
            items.iter().take(8).skip(3),
            items.iter().take(3).skip(8),
            items.iter().take(0),
            items.iter().take(7).take(3).skip(1).skip(1),
            items.iter().skip(2).take(9).skip(3).take(4),
            items.iter().enumerate().take(4),
            items.iter().rev().skip(2),
            (items.iter().take(6)).rev().skip(2).enumerate().take(0x3_usize),
            items.iter().take(1_000_000),
            items.iter().skip(5).skip(3),
            items.iter().take(5).skip(10),
            items.iter().take(5).skip(5),
            items.iter().rev().take(5),
            items.iter().take(5).rev().skip(2),
            items.iter().enumerate().skip(3).take(4),
            items.iter().skip(0).take(13),
        );
    }

    /// Compares the limit of a chain with what it visits if a filter leaves out none, some or all elements.
    #[test]
    fn a_filter_only_leaves_a_limit() {
        macro_rules! check {
            ($items:ident, $keeps:ident, $find:ident => $($iterator:expr),* $(,)?) => {
                $({
                    let iterator: Expr = parse_quote!($iterator);
                    let chain = Chain::of(&iterator, &is_constant);
                    for length in 0..14_usize {
                        let window = chain.window(Some(Size::Constant(length as u64))).unwrap();
                        assert!(window.is_partial);
                        let Some(Size::Constant(size)) = window.size else {
                            unreachable!("the length is known");
                        };
                        let most = window.limit.map_or(size, |limit| limit.min(size));
                        let elements: Vec<usize> = (0..length).collect();
                        let $items = &elements[..];
                        let counts = [1, 2, 3, usize::MAX].map(|divisor| {
                            let $keeps = |item: &&usize| (**item + 1) % divisor == 0;
                            let $find = |item| Some(item).filter($keeps);
                            let _ = &$find;
                            $iterator.count() as u64
                        });
                        assert_eq!(counts.iter().max(), Some(&most), "{length}");
                    }
                })*
            };
        }
        check!(items, keeps, find =>
            items.iter().filter(keeps),
            items.iter().filter(keeps).take(5),
            items.iter().take(5).filter(keeps),
            items.iter().filter(keeps).skip(5),
            items.iter().skip(5).filter_map(find).take(3),
            items.iter().take(9).filter(keeps).skip(2).filter_map(find).take(4),
        );
    }

    #[test]
    fn other_methods_are_not_followed() {
        let iterators: [Expr; 10] = [
            parse_quote!(items.iter().take(limit())),
            parse_quote!(items.iter().take(LIMITS[0])),
            parse_quote!(items.iter().take(N)),
            parse_quote!(items.iter().take(Self::LIMIT)),
            parse_quote!(items.iter().take(1, 2)),
            parse_quote!(items.iter().take::<u8>(1)),
            parse_quote!(items.iter().take(1_000_000_000_000_000_000)),
            parse_quote!(items.iter().skip(-1)),
            parse_quote!(items.iter().chain(others)),
            parse_quote!(items.iter().rev(1)),
        ];
        for iterator in &iterators {
            assert!(Chain::of(iterator, &is_constant).is_empty());
        }
        let partial: Expr = parse_quote!(items.iter().take(5).filter(f).skip(1));
        let window = Chain::of(&partial, &is_constant).window(None).unwrap();
        assert_eq!((window.limit, window.is_partial), (Some(4), true));
    }

    #[test]
    fn constants_are_left_to_the_compiler() {
        let iterator: Expr = parse_quote!(
            items
                .iter()
                .skip(2)
                .enumerate()
                .take(config::PAGE)
                .filter(f)
        );
        let chain = Chain::of(&iterator, &is_constant);
        assert!(chain.window(None).is_none() && chain.is_limited() && !chain.is_whole());
        let selection = crate::environment::compact(chain.selection().unwrap().into_type());
        let selection = selection.replace("::efekt::__private::", "");
        assert!(selection.starts_with(
            "(Skipping<::efekt::grade::Times<2>>,(Taking<Digits<{decimal(config::PAGE,0u32)}"
        ));
        assert!(selection.ends_with("(Choosing,())))"), "{selection}");
        let literal: Expr = parse_quote!(items.iter().skip(2).take(3));
        assert!(Chain::of(&literal, &is_constant).selection().is_none());
    }
}
