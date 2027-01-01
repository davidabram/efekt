//! Labels that differ only in their lifetimes are different effects.
//!
//! Only the borrow checker can tell them apart, and it ignores code that is never executed.

use core::marker::PhantomData;

use efekt::{Computation, Effect, effect, grade, service};

/// Something that has been borrowed for exactly `'a`.
struct Lent<'a>(PhantomData<fn(&'a ()) -> &'a ()>);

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

fn lend_or_keep<'a, R>(
    _: &'a u64,
) -> Effect<
    impl Computation<
        R,
        Output = u64,
        Error = String,
        Grade = grade!(Lent<'a> = at_most(1), Lent<'static> = exactly(0)),
    >,
> {
    Effect::succeed(1).assume_grade()
}

#[effect]
#[effects(Lent<'a> = exactly(1))]
async fn right<'a>(book: &'a u64) -> Result<u64, String> {
    lend(book).await
}

#[effect]
#[requires(Library)]
#[effects(Lent<'a> = exactly(1))]
async fn a_service_lends_forever<'a>(_book: &'a u64) -> Result<u64, String> {
    env.library().lend_forever().await
}

#[effect]
#[effects(Lent<'a> = exactly(1))]
async fn lends_another_book<'a, 'b>(_book: &'a u64, other: &'b u64) -> Result<u64, String> {
    lend(other).await
}

#[effect]
#[effects(Lent<'static> = exactly(1))]
async fn claims_to_lend_forever<'a>(book: &'a u64) -> Result<u64, String> {
    lend(book).await
}

#[effect]
#[effects(Lent<'a> = at_most(1))]
async fn both_labels_are_one<'a>(book: &'a u64) -> Result<u64, String> {
    lend_or_keep(book).await
}

#[effect]
#[effects(Lent<'a> = at_most(3))]
async fn in_a_loop<'a, 'b>(_book: &'a u64, other: &'b u64) -> Result<u64, String> {
    for _ in 0..3 {
        lend(other).await?;
    }
    Ok(0)
}

#[effect]
#[effects(Lent<'a> = at_most(4))]
async fn in_a_loop_without_exits<'a, 'b>(_book: &'a u64, other: &'b u64) -> Result<u64, String> {
    for _ in 0..4 {
        let _ = lend(other).await;
    }
    Ok(0)
}

#[effect]
#[effects(on_ok(Lent<'a> = exactly(1)), on_err(Lent<'a> = between(1, 2)))]
async fn after_a_failure<'a, 'b>(book: &'a u64, other: &'b u64) -> Result<u64, String> {
    let result = lend(book).await;
    if result.is_err() {
        let _ = lend(other).await;
    }
    result
}

fn checked_by_hand<'a, R>(
    book: &'a u64,
) -> Effect<
    impl Computation<R, Output = u64, Error = String, Grade = grade!(Lent<'static> = exactly(1))>,
> {
    lend(book).check_grade()
}

fn main() {}
