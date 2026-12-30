use efekt::{Computation, Effect};
use user_activation::{ActivationError, HasDatabase, User, activate_user};

fn activate_quietly<R: HasDatabase>(
    id: u64,
) -> Effect<impl Computation<R, Output = User, Error = ActivationError>> {
    activate_user(id)
}

fn main() {}
