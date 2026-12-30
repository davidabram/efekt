use efekt::{Computation, Effect, effect};

use crate::{
    ActivationError, Database, DatabaseError, HasDatabase, HasMailer, Mailer, MailerError, User,
};

/// Loads a user.
#[effect]
#[requires(Database)]
pub async fn load_user(id: u64) -> Result<User, DatabaseError> {
    env.database().find_user(id).await
}

/// Saves a user.
#[effect]
#[requires(Database)]
pub async fn save_user(user: &User) -> Result<(), DatabaseError> {
    env.database().save_user(user).await
}

/// Sends the welcome message to a user.
#[effect]
#[requires(Mailer)]
pub async fn send_welcome(user: &User) -> Result<(), MailerError> {
    env.mailer().send_welcome(user).await
}

/// Loads an inactive user, saves it as active and sends the welcome message.
#[effect]
#[requires(Database, Mailer)]
pub async fn activate_user(id: u64) -> Result<User, ActivationError> {
    let mut user = load_user(id).await?;
    if user.active {
        return Err(ActivationError::AlreadyActive(id));
    }
    user.active = true;
    save_user(&user).await?;
    send_welcome(&user).await?;
    Ok(user)
}

/// Activates a user, then runs `on_success` in the same environment.
///
/// The requirements of `on_success` become requirements of the result. This function does without
/// `#[effect]`, because combinators already describe all that it does.
pub fn activate_user_then<R: HasDatabase + HasMailer, A>(
    id: u64,
    on_success: Effect<impl Computation<R, Output = A, Error = ActivationError>>,
) -> Effect<impl Computation<R, Output = (User, A), Error = ActivationError>> {
    activate_user(id).zip(on_success)
}
