//! Names that do not mean what they seem to, where a description relies on the length of a list.

use efekt::{effect, service};

struct Read;

#[service]
trait Store {
    #[emits(Read)]
    async fn read(&self, id: &u64) -> Result<u64, String>;
}

trait Endless {
    fn is_empty(self) -> bool;
    fn len(&self) -> usize;
}

impl Endless for [u64; 2] {
    fn is_empty(self) -> bool {
        false
    }

    fn len(&self) -> usize {
        usize::MAX
    }
}

#[effect]
#[requires(Store)]
#[effects(Read = at_most(ids.len()))]
async fn by_value(ids: &[u64; 2]) -> Result<(), String> {
    if ids.is_empty() {
        return Ok(());
    }
    env.store().read(&0).await?;
    Ok(())
}

#[effect]
#[requires(Store)]
#[effects(Read = at_most(ids.len()))]
async fn by_reference(ids: [u64; 2]) -> Result<(), String> {
    if ids.len() > 1 {
        env.store().read(&0).await?;
    }
    Ok(())
}

#[effect]
#[requires(Store)]
#[effects(Read = exactly(ids.len()))]
async fn constant(ids: &[u64]) -> Result<(), String> {
    #[expect(non_upper_case_globals)]
    const head: &u64 = &0;
    let Some((head, tail)) = ids.split_first() else {
        return Ok(());
    };
    let _ = env.store().read(head).await;
    for id in tail {
        let _ = env.store().read(id).await;
    }
    Ok(())
}

trait Invented: Sized {
    fn first(self) -> Option<u64> {
        Some(0)
    }

    fn iter(self) -> std::slice::Iter<'static, u64> {
        [0; 8].iter()
    }
}

impl<const N: usize> Invented for &[u64; N] {}

#[effect]
#[requires(Store)]
#[effects(Read = at_most(ids.len()))]
async fn borrowed_for_the_method<const N: usize>(ids: [u64; N]) -> Result<(), String> {
    if let Some(id) = (&ids).first() {
        env.store().read(&id).await?;
    }
    Ok(())
}

#[effect]
#[requires(Store)]
#[effects(Read = at_most(ids.len()))]
async fn borrowed_for_the_loop<const N: usize>(ids: [u64; N]) -> Result<(), String> {
    for id in (&ids).iter() {
        env.store().read(id).await?;
    }
    Ok(())
}

#[effect]
#[requires(Store)]
#[effects(Read = at_most(ids.len()))]
async fn alias_in_parentheses<const N: usize>(ids: [u64; N]) -> Result<(), String> {
    #[expect(unused_parens)]
    let (list) = ids;
    if let Some(id) = list.first() {
        env.store().read(&id).await?;
    }
    Ok(())
}

mod nothing {
    #[expect(non_upper_case_globals)]
    pub const None: Option<()> = Some(());
}

#[effect]
#[requires(Store)]
#[effects(Read = at_most(ids.len()))]
async fn replaced_variant(ids: &[()]) -> Result<(), String> {
    use nothing::None;
    match ids.first().copied() {
        None => {}
        _ => {}
    }
    match ids.first() {
        None => return Ok(()),
        _ => {}
    }
    env.store().read(&0).await?;
    Ok(())
}

fn main() {}
