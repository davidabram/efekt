use efekt::{effect, grade, service};

struct Read;
struct Write;

#[effect]
#[effects(Read)]
async fn without_a_bound() -> Result<(), String> {
    Ok(())
}

#[effect]
#[effects(Read = 1)]
async fn number_without_a_bound() -> Result<(), String> {
    Ok(())
}

#[effect]
#[effects(Read = exact(1))]
async fn unknown_bound() -> Result<(), String> {
    Ok(())
}

#[effect]
#[effects(Read = exactly(ids.len()))]
async fn symbolic(ids: &[u64]) -> Result<(), String> {
    Ok(())
}

#[effect]
#[effects(Read = exactly(-1))]
async fn negative() -> Result<(), String> {
    Ok(())
}

#[effect]
#[effects(Read = exactly(1.5))]
async fn fraction() -> Result<(), String> {
    Ok(())
}

#[effect]
#[effects(Read = exactly(18_446_744_073_709_551_616))]
async fn too_large() -> Result<(), String> {
    Ok(())
}

#[effect]
#[effects(Read = between(2, 1))]
async fn reversed() -> Result<(), String> {
    Ok(())
}

#[effect]
#[effects(Read = exactly(1), Write = exactly(1), Read = at_most(2))]
async fn duplicate() -> Result<(), String> {
    Ok(())
}

#[effect]
#[effects]
async fn without_a_list() -> Result<(), String> {
    Ok(())
}

#[effect]
#[effects()]
async fn guarded(id: u64) -> Result<(), String> {
    match id {
        0 if other().await? => Ok(()),
        _ => Ok(()),
    }
}

#[effect]
#[effects()]
async fn awaits_in_a_macro() -> Result<Vec<bool>, String> {
    Ok(vec![other().await?])
}

#[effect]
#[effects()]
async fn other() -> Result<bool, String> {
    Ok(true)
}

type Wrong = grade!(Read);

#[service]
trait Synchronous {
    #[emits(Read)]
    fn find(&self) -> u64;
}

#[service]
trait Consuming {
    #[emits(Read)]
    async fn find(self) -> u64;
}

#[service]
trait Mutable {
    #[emits(Read)]
    async fn find(&mut self) -> u64;
}

#[service]
trait Duplicate {
    #[emits(Read, Read)]
    async fn find(&self) -> u64;
}

#[service]
trait Conditional {
    #[cfg_attr(all(), cfg_attr(not(test), emits(Read)))]
    async fn find(&self) -> u64;
}

#[service]
trait Repeated {
    #[emits(Read)]
    #[emits(Write)]
    async fn find(&self) -> u64;
}

fn main() {}
