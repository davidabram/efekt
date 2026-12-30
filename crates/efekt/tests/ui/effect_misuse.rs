use efekt::{effect, service};

#[service]
trait Database {}

#[effect]
fn not_async() -> Result<(), ()> {
    Ok(())
}

#[effect]
async fn no_return_type() {}

#[effect]
async fn tuple() -> (u64, u64) {
    (1, 2)
}

struct Users;

impl Users {
    #[effect]
    async fn receiver(&self) -> Result<(), ()> {
        Ok(())
    }
}

#[effect]
async extern "C" fn foreign() -> Result<(), ()> {
    Ok(())
}

#[effect]
struct NotAFunction;

#[effect(send)]
async fn unknown_option() -> Result<(), ()> {
    Ok(())
}

#[effect(env = "1st")]
async fn invalid_environment() -> Result<(), ()> {
    Ok(())
}

#[effect(env = "env: R")]
async fn unknown_parameter() -> Result<(), ()> {
    Ok(())
}

#[effect(env = "id")]
async fn conflicting_environment((id, _): (u64, u64)) -> Result<u64, ()> {
    Ok(id)
}

#[requires(Database)]
#[effect]
async fn wrong_order() -> Result<(), ()> {
    Ok(())
}

fn main() {}
