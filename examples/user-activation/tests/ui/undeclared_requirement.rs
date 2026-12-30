use efekt::Effect;
use user_activation::{ActivationError, HasDatabase, User, activate_user};

fn activate_quietly<R: HasDatabase>(
    id: u64,
) -> Effect<impl AsyncFnOnce(&R) -> Result<User, ActivationError>> {
    activate_user(id)
}

fn main() {}
