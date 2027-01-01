//! Tokens of generated code that occurs often.
//!
//! `quote!` adds each part to a stream on its own, and each time the compiler has to be asked. That is easier to
//! read, but it takes most of the time of a macro that generates many calls. These functions collect the
//! tokens first.

use proc_macro2::{Delimiter, Group, Ident, Punct, Spacing, Span, TokenTree};

pub fn punct(character: char, span: Span) -> TokenTree {
    let mut punct = Punct::new(character, Spacing::Alone);
    punct.set_span(span);
    punct.into()
}

pub fn group(
    delimiter: Delimiter,
    tokens: impl IntoIterator<Item = TokenTree>,
    span: Span,
) -> TokenTree {
    let mut group = Group::new(delimiter, tokens.into_iter().collect());
    group.set_span(span);
    group.into()
}

/// Adds `::` and a name for each part of a path.
pub fn path(tokens: &mut Vec<TokenTree>, names: &[&str], span: Span) {
    for name in names {
        let mut colon = Punct::new(':', Spacing::Joint);
        colon.set_span(span);
        tokens.extend([
            colon.into(),
            punct(':', span),
            Ident::new(name, span).into(),
        ]);
    }
}
