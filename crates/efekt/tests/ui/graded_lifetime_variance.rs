//! A label is a different effect with another lifetime, even if the compiler could convert one into the other.

use core::marker::PhantomData;

use efekt::{Computation, Effect, effect, grade, service};

/// A label whose lifetime can become shorter.
struct Longer<'a>(PhantomData<&'a ()>);

/// A label whose lifetime can become longer.
struct Shorter<'a>(PhantomData<fn(&'a ())>);

#[service]
trait Library {
    #[emits(Longer<'static>)]
    async fn longest(&self) -> Result<u64, String>;

    #[emits(Shorter<'static>)]
    async fn shortest(&self) -> Result<u64, String>;
}

fn longer<'a, R>(
    _: &'a u64,
) -> Effect<
    impl Computation<R, Output = u64, Error = String, Grade = grade!(Longer<'a> = exactly(1))>,
> {
    Effect::succeed(1).assume_grade()
}

fn shorter<'a, R>(
    _: &'a u64,
) -> Effect<
    impl Computation<R, Output = u64, Error = String, Grade = grade!(Shorter<'a> = exactly(1))>,
> {
    Effect::succeed(1).assume_grade()
}

#[effect]
#[effects(Longer<'static> = exactly(1))]
async fn claims_the_longest<'a>(book: &'a u64) -> Result<u64, String> {
    longer(book).await
}

#[effect]
#[effects(Longer<'a> = exactly(1))]
async fn claims_a_longer_one<'a>(_book: &'a u64) -> Result<u64, String> {
    let other = 1;
    longer(&other).await
}

#[effect]
#[requires(Library)]
#[effects(Longer<'a> = exactly(1))]
async fn claims_less_than_the_longest<'a>(_book: &'a u64) -> Result<u64, String> {
    env.library().longest().await
}

#[effect]
#[requires(Library)]
#[effects(Shorter<'a> = exactly(1))]
async fn claims_less_than_the_shortest<'a>(_book: &'a u64) -> Result<u64, String> {
    env.library().shortest().await
}

#[effect]
#[effects(Shorter<'a> = exactly(1))]
async fn claims_another_one<'a, 'b>(_book: &'a u64, other: &'b u64) -> Result<u64, String> {
    shorter(other).await
}

#[effect]
#[effects(Longer<'static> = exactly(books.len()))]
async fn for_each_book(books: &[u64]) -> Result<u64, String> {
    for book in books {
        let _ = longer(book).await;
    }
    Ok(0)
}

fn main() {}
