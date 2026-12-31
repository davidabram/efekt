//! Writes groups for outcomes that are incomplete or that contradict each other.

use efekt::{effect, grade, service};

pub struct Read;

#[effect]
#[effects(on_ok(Read = exactly(1)))]
async fn no_error() -> Result<(), ()> {
    Ok(())
}

#[effect]
#[effects(Read = exactly(1), on_err())]
async fn no_success() -> Result<(), ()> {
    Ok(())
}

#[effect]
#[effects(on_ok(), on_err(), on_ok())]
async fn twice() -> Result<(), ()> {
    Ok(())
}

#[effect]
#[effects(on_ok(), on_err())]
#[effects(on_err())]
async fn twice_in_two_attributes() -> Result<(), ()> {
    Ok(())
}

#[effect]
#[effects(on_ok(Read = exactly(1), Read = exactly(1)), on_err())]
async fn label_twice() -> Result<(), ()> {
    Ok(())
}

#[effect]
#[effects(Read = exactly(1), on_ok(Read = exactly(1)), on_err())]
async fn label_inside_and_outside() -> Result<(), ()> {
    Ok(())
}

#[effect]
#[effects(on_ok(on_err()), on_err())]
async fn nested_groups() -> Result<(), ()> {
    Ok(())
}

#[effect]
#[effects(on_ok, on_err)]
async fn no_parentheses() -> Result<(), ()> {
    Ok(())
}

#[effect]
#[effects(on_ok(Read), on_err())]
async fn no_bound() -> Result<(), ()> {
    Ok(())
}

#[effect]
#[effects(on_ok(Read = between(2, 1)), on_err())]
async fn no_range() -> Result<(), ()> {
    Ok(())
}

#[service]
trait Store {
    #[emits(on_ok(Read), on_err())]
    async fn read(&self) -> Result<(), ()>;
}

type Incomplete = grade!(on_ok(Read = exactly(1)));

fn main() {}
