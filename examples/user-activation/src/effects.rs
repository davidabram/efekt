use efekt::{Computation, Effect};

use crate::{
    ActivationError, Database, DatabaseError, HasDatabase, HasMailer, Mailer, MailerError, User,
};

/// Loads a user.
pub fn load_user<R: HasDatabase>(
    id: u64,
) -> Effect<impl Computation<R, Output = User, Error = DatabaseError>> {
    Effect::from_env(async move |env: &R| env.database().find_user(id).await)
}

/// Saves a user and returns it.
pub fn save_user<R: HasDatabase>(
    user: User,
) -> Effect<impl Computation<R, Output = User, Error = DatabaseError>> {
    Effect::from_env(async move |env: &R| {
        env.database().save_user(&user).await?;
        Ok(user)
    })
}

/// Sends the welcome message to a user and returns the user.
pub fn send_welcome<R: HasMailer>(
    user: User,
) -> Effect<impl Computation<R, Output = User, Error = MailerError>> {
    Effect::from_env(async move |env: &R| {
        env.mailer().send_welcome(&user).await?;
        Ok(user)
    })
}

/// Loads an inactive user, saves it as active and sends the welcome message.
pub fn activate_user<R: HasDatabase + HasMailer>(
    id: u64,
) -> Effect<impl Computation<R, Output = User, Error = ActivationError>> {
    load_user(id)
        .map_err(ActivationError::Database)
        .and_then(|user| Effect::from_fn(move || activate(user)))
        .and_then(|user| save_user(user).map_err(ActivationError::Database))
        .and_then(|user| send_welcome(user).map_err(ActivationError::Mailer))
}

/// Activates a user, then runs `on_success` in the same environment.
///
/// The requirements of `on_success` become requirements of the result.
pub fn activate_user_then<R: HasDatabase + HasMailer, A>(
    id: u64,
    on_success: Effect<impl Computation<R, Output = A, Error = ActivationError>>,
) -> Effect<impl Computation<R, Output = (User, A), Error = ActivationError>> {
    activate_user(id).zip(on_success)
}

fn activate(user: User) -> Result<User, ActivationError> {
    if user.active {
        Err(ActivationError::AlreadyActive(user.id))
    } else {
        Ok(User {
            active: true,
            ..user
        })
    }
}
