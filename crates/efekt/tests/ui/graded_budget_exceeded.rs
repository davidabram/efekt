use efekt::{Computation, Effect, effect, grade, service};

struct Read;

#[service]
trait Database {
    #[emits(Read)]
    async fn find_user(&self, id: u64) -> Result<u64, String>;

    #[emits(Read = 12)]
    async fn find_dozen(&self) -> Result<u64, String>;
}

#[effect]
#[requires(Database)]
#[effects(Read = exactly(1))]
async fn load(id: u64) -> Result<u64, String> {
    env.database().find_user(id).await
}

#[effect]
#[requires(Database)]
#[effects(Read = at_most(1))]
async fn load_pair(first: u64, second: u64) -> Result<(u64, u64), String> {
    let first = load(first).await?;
    let second = load(second).await?;
    Ok((first, second))
}

#[effect]
#[requires(Database)]
#[effects(Read = at_most(11))]
async fn load_dozen() -> Result<u64, String> {
    env.database().find_dozen().await
}

#[effect]
#[requires(Database)]
#[effects(Read = between(1, 9))]
async fn load_all(ids: &[u64]) -> Result<(), String> {
    for id in ids {
        load(*id).await?;
    }
    Ok(())
}

#[effect]
#[requires(Database)]
#[effects(Read = at_most(2))]
async fn load_in_branches(id: u64) -> Result<u64, String> {
    let user = match id {
        0 => load(1).await?,
        _ => load(load(id).await?).await?,
    };
    load(user).await
}

type AtMostOnce = grade!(Read = at_most(1));

fn load_twice<R: HasDatabase>()
-> Effect<impl Computation<R, Output = (u64, u64), Error = String, Grade = AtMostOnce>> {
    load(1).zip(load(2)).check_grade()
}

fn main() {}
