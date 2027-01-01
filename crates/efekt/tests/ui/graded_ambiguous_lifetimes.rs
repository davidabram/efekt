//! Contracts that leave out a lifetime which the parameters do not determine.

use core::marker::PhantomData;

use efekt::effect;

struct Lent<'a>(PhantomData<fn(&'a ()) -> &'a ()>);

struct Access<T: ?Sized>(PhantomData<fn(&T) -> &T>);

#[effect]
#[effects(Lent<'_> = at_most(1))]
async fn one_of_two<'a, 'b>(first: &'a u64, second: &'b u64) -> Result<u64, String> {
    Ok(first + second)
}

#[effect]
#[effects(Access<&str> = at_most(1))]
async fn one_of_none(id: u64) -> Result<u64, String> {
    Ok(id)
}

#[effect]
#[effects(Lent<'_> = at_most(ids.len()))]
async fn one_of_two_with_a_length(ids: &[u64], other: &u64) -> Result<u64, String> {
    Ok(ids[0] + other)
}

fn main() {}
