//! Provides the services of another crate, from a crate that calls `efekt` something else.
//!
//! The macros generate paths that start with `::efekt`. The `extern crate` item makes them resolve.

extern crate fx as efekt;

use fx::{Computation, Effect, Environment, service};
use user_activation::{
    ActivationError, HasDatabase, HasMailer, Mailer as Notifications, User, activate_user,
};

/// Tells the time.
#[service(send, accessor = "time")]
pub trait Clock {
    /// Returns the current time.
    async fn now(&self) -> u64;
}

/// An environment that combines services from both crates.
#[derive(Default, Environment)]
pub struct App<D, M, C> {
    /// The database, named by its path.
    #[provides(user_activation::Database)]
    pub database: D,
    /// The mailer, named by a renamed import.
    #[provides(Notifications)]
    pub mailer: M,
    /// The clock.
    #[provides(Clock)]
    pub clock: C,
}

/// Activates a user and returns when that happened.
pub fn activate_now<R: HasDatabase + HasMailer + HasClock>(
    id: u64,
) -> Effect<impl Computation<R, Output = (User, u64), Error = ActivationError>> {
    activate_user(id).zip(Effect::from_env(async |env: &R| Ok(env.time().now().await)))
}

#[cfg(test)]
mod tests {
    use user_activation::{InMemoryDatabase, RecordingMailer};

    use super::*;

    struct FixedClock(u64);

    impl Clock for FixedClock {
        async fn now(&self) -> u64 {
            self.0
        }
    }

    #[test]
    fn services_and_effects_from_two_crates_share_an_environment() {
        let user = |active| User {
            id: 42,
            email: "ada@example.com".to_owned(),
            active,
        };
        let app = App {
            database: InMemoryDatabase::new([user(false)]),
            mailer: RecordingMailer::default(),
            clock: FixedClock(7),
        };

        let result = pollster::block_on(activate_now(42).run_with(&app));

        assert_eq!(result, Ok((user(true), 7)));
        assert_eq!(app.mailer.recipients(), ["ada@example.com"]);
    }
}
