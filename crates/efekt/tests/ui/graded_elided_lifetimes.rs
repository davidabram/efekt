//! Contracts that leave out a lifetime, and functions that perform the effect for another one.
//!
//! In a signature, the lifetime is that of the parameter. Every function with `#[effect]` here but `lends`
//! states something false to its callers.

use core::marker::PhantomData;

use efekt::{Computation, Effect, effect, grade, service};

/// Something that has been borrowed for exactly `'a`.
struct Lent<'a>(PhantomData<fn(&'a ()) -> &'a ()>);

struct Access<T: ?Sized>(PhantomData<fn(&T) -> &T>);

trait Page {}

type Borrowed<'a> = Lent<'a>;

macro_rules! label {
    () => { Lent<'_> };
}

#[service]
trait Library {
    #[emits(Lent<'static>)]
    async fn lend_forever(&self) -> Result<u64, String>;
}

fn lend<'a, R>(
    _: &'a u64,
) -> Effect<impl Computation<R, Output = u64, Error = String, Grade = grade!(Lent<'a> = exactly(1))>>
{
    Effect::succeed(1).assume_grade()
}

macro_rules! access {
    ($name:ident, $label:ty) => {
        fn $name<'a, R>(
            _: &'a u64,
        ) -> Effect<
            impl Computation<
                R,
                Output = u64,
                Error = String,
                Grade = grade!(Access<$label> = exactly(1)),
            >,
        > {
            Effect::succeed(1).assume_grade()
        }
    };
}

access!(lend_in_access, Lent<'a>);
access!(read_text, Option<&'a str>);
access!(read_page, Box<dyn Page + 'a>);

/// The caller's book is not lent at all.
#[effect]
#[effects(Lent<'_> = exactly(1))]
async fn lends_its_own_book(_book: &u64) -> Result<u64, String> {
    let other = 1;
    lend(&other).await
}

#[effect]
#[requires(Library)]
#[effects(Lent<'_> = exactly(1))]
async fn lends_forever(_book: &u64) -> Result<u64, String> {
    env.library().lend_forever().await
}

#[effect]
#[requires(Library)]
#[effects(Lent = exactly(1))]
async fn hidden(_book: &u64) -> Result<u64, String> {
    env.library().lend_forever().await
}

#[effect]
#[requires(Library)]
#[effects(Borrowed = exactly(1))]
async fn hidden_by_an_alias(_book: &u64) -> Result<u64, String> {
    env.library().lend_forever().await
}

#[effect]
#[effects(Access<label!()> = exactly(1))]
async fn hidden_by_a_macro(_book: &u64) -> Result<u64, String> {
    let other = 1;
    lend_in_access(&other).await
}

#[effect]
#[effects(Access<Option<&str>> = exactly(1))]
async fn in_a_reference(_book: &u64) -> Result<u64, String> {
    let other = 1;
    read_text(&other).await
}

/// In a signature, `Box<dyn Page>` is `Box<dyn Page + 'static>`.
#[effect]
#[effects(Access<Box<dyn Page>> = exactly(1))]
async fn in_a_trait_object(book: &u64) -> Result<u64, String> {
    read_page(book).await
}

#[effect]
#[effects(Lent<'_> = exactly(3))]
async fn in_a_loop(_book: &u64) -> Result<u64, String> {
    let other = 1;
    for _ in 0..3 {
        let _ = lend(&other).await;
    }
    Ok(other)
}

#[effect]
#[effects(on_ok(Lent<'_> = exactly(1)), on_err(Lent<'_> = exactly(2)))]
async fn after_an_error(book: &u64) -> Result<u64, String> {
    let result = lend(book).await;
    if result.is_err() {
        let other = 1;
        let _ = lend(&other).await;
    }
    result
}

#[effect]
#[effects(Lent<'_> = exactly(books.len()))]
async fn for_each_book(books: &[u64]) -> Result<u64, String> {
    let other = 1;
    for _ in books {
        let _ = lend(&other).await;
    }
    Ok(other)
}

#[effect]
#[effects(Lent<'_> = exactly(1))]
async fn lends(book: &u64) -> Result<u64, String> {
    lend(book).await
}

#[effect]
#[effects(Lent<'_> = exactly(1))]
async fn calls_another_function(_book: &u64) -> Result<u64, String> {
    let other = 1;
    lends(&other).await
}

fn main() {}
