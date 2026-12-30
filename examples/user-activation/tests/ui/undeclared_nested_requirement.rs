use efekt::effect;
use user_activation::{ActivationError, Database, HasDatabase, User, activate_user, load_user};

#[effect]
#[requires(Database)]
async fn activate_quietly(id: u64) -> Result<User, ActivationError> {
    load_user(id).await?;
    activate_user(id).await
}

#[effect]
async fn activate_silently(id: u64) -> Result<User, ActivationError> {
    env.database();
    activate_quietly(id).await
}

fn main() {}
