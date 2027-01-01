//! Labels with lifetimes, in every way that Rust allows to write them.
//!
//! A lifetime that is left out means the same as in the rest of the signature.

#![deny(warnings)]
#![allow(mismatched_lifetime_syntaxes, reason = "one of the labels hides its lifetime")]

use core::marker::PhantomData;

use efekt::{Computation, Effect, effect, grade};

/// Something that has been borrowed for exactly `'a`.
struct Lent<'a>(PhantomData<fn(&'a ()) -> &'a ()>);

/// The compiler could shorten the lifetime of this label, and extend that of the other one.
struct Longer<'a>(PhantomData<&'a ()>);
struct Shorter<'a>(PhantomData<fn(&'a ())>);

struct Access<T: ?Sized>(PhantomData<fn(&T) -> &T>);

trait Page {}

trait Kind {
    type Label;
}

impl<'a> Kind for &'a u64 {
    type Label = Lent<'a>;
}

type Borrowed<'a> = Lent<'a>;

macro_rules! access {
    ($name:ident, $label:ty) => {
        fn $name<'a, R>(
            _: &'a u64,
        ) -> Effect<
            impl Computation<
                R,
                Output = (),
                Error = (),
                Grade = grade!(Access<$label> = exactly(1)),
            >,
        > {
            Effect::succeed(()).assume_grade()
        }
    };
}

access!(read_text, &'a str);
access!(read_number, Option<&'a u64>);
access!(lend_in_access, Lent<'a>);
access!(read_page, dyn Page + 'a);
access!(call, fn(&u64) -> &u64);
access!(longer, Longer<'a>);
access!(shorter, Shorter<'a>);

fn lend<'a, R>(
    _: &'a u64,
) -> Effect<impl Computation<R, Output = (), Error = (), Grade = grade!(Lent<'a> = exactly(1))>> {
    Effect::succeed(()).assume_grade()
}

#[effect]
#[effects(Lent<'a> = exactly(1))]
async fn named<'a, 'b>(_other: &'b u64, book: &'a u64) -> Result<(), ()> {
    lend(book).await
}

#[effect]
#[effects(Lent<'_> = exactly(1))]
async fn elided(book: &u64) -> Result<(), ()> {
    lend(book).await
}

#[effect]
#[effects(Lent = exactly(1))]
async fn hidden(book: &u64) -> Result<(), ()> {
    elided(book).await
}

#[effect]
#[effects(Borrowed<'_> = exactly(1))]
async fn alias(book: &u64) -> Result<(), ()> {
    lend(book).await
}

#[effect]
#[effects(Access<&str> = exactly(1), Access<Option<&'_ u64>> = exactly(1))]
async fn references(book: &u64) -> Result<(), ()> {
    let _ = read_text(book).await;
    read_number(book).await
}

#[effect]
#[effects(Access<<&u64 as Kind>::Label> = exactly(1))]
async fn associated_type(book: &u64) -> Result<(), ()> {
    lend_in_access(book).await
}

#[effect]
#[effects(Access<dyn Page + '_> = exactly(1), Access<fn(&u64) -> &u64> = exactly(1))]
async fn trait_object_and_function(book: &u64) -> Result<(), ()> {
    let _ = read_page(book).await;
    call(book).await
}

#[effect]
#[effects(Access<Longer<'a>> = exactly(1), Access<Shorter<'a>> = exactly(1))]
async fn other_variance<'a>(book: &'a u64) -> Result<(), ()> {
    let _ = longer(book).await;
    shorter(book).await
}

/// A longer borrow can be passed on as a shorter one, so the label is the right one.
#[effect]
#[effects(Lent<'a> = exactly(1))]
async fn reborrowed<'a, 'b: 'a>(_first: &'a u64, second: &'b u64) -> Result<(), ()> {
    lend(second).await
}

#[effect]
#[effects(Lent<'_> = exactly(3))]
async fn repeated(book: &u64) -> Result<(), ()> {
    for _ in 0..3 {
        let _ = lend(book).await;
    }
    Ok(())
}

#[effect]
#[effects(on_ok(Lent<'_> = exactly(1)), on_err(Lent<'_> = exactly(2)))]
async fn by_outcome(book: &u64) -> Result<(), ()> {
    let result = lend(book).await;
    if result.is_err() {
        let _ = lend(book).await;
    }
    result
}

#[effect]
#[effects(Lent<'_> = exactly(books.len()))]
async fn by_length(books: &[u64]) -> Result<(), ()> {
    for book in books {
        let _ = lend(book).await;
    }
    Ok(())
}

#[effect]
#[effects(Lent<'a> = exactly(2 * books.len()))]
async fn by_length_of_another_function<'a>(books: &'a [u64], others: &[u64]) -> Result<(), ()> {
    let _ = others;
    let _ = by_length(books).await;
    by_length(books).await
}

fn by_hand<R>(
    book: &u64,
) -> Effect<impl Computation<R, Output = (), Error = (), Grade = grade!(Lent<'_> = at_most(1))>> {
    elided(book).check_grade()
}

struct Shelf<'a>(&'a u64);

impl<'a> Shelf<'a> {
    #[effect]
    #[effects(Lent<'a> = exactly(1))]
    async fn take(shelf: Self) -> Result<(), ()> {
        lend(shelf.0).await
    }
}

fn main() {
    let (book, other) = (1, 2);
    let effects = named(&other, &book)
        .and_then(|()| hidden(&book))
        .and_then(|()| alias(&book))
        .and_then(|()| references(&book))
        .and_then(|()| associated_type(&book))
        .and_then(|()| trait_object_and_function(&book))
        .and_then(|()| other_variance(&book))
        .and_then(|()| reborrowed(&other, &book))
        .and_then(|()| repeated(&book))
        .and_then(|()| by_outcome(&book))
        .and_then(|()| by_length_of_another_function(&[1, 2], &[3]))
        .and_then(|()| by_hand(&book))
        .and_then(|()| Shelf::take(Shelf(&book)));
    assert_eq!(pollster::block_on(effects.run()), Ok(()));
}
