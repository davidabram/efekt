//! How thorough the tests are.

use std::env;

use hegel::{HealthCheck, Settings};

/// The variable that selects a profile.
pub const VARIABLE: &str = "EFEKT_TESTING_PROFILE";

/// How many cases a property tries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Profile {
    /// Part of every `cargo test`.
    Fast,
    /// For changes of the checker.
    Extended,
    /// For releases.
    Stress,
}

impl Profile {
    /// The profile that [`VARIABLE`] selects.
    ///
    /// # Panics
    ///
    /// Panics if there is no such profile.
    #[must_use]
    pub fn current() -> Self {
        match env::var(VARIABLE).as_deref() {
            Err(_) | Ok("" | "fast") => Self::Fast,
            Ok("extended") => Self::Extended,
            Ok("stress") => Self::Stress,
            Ok(other) => panic!("unknown profile `{other}`"),
        }
    }

    /// Chooses the value for this profile.
    #[must_use]
    pub fn choose<T>(self, fast: T, extended: T, stress: T) -> T {
        match self {
            Self::Fast => fast,
            Self::Extended => extended,
            Self::Stress => stress,
        }
    }
}

/// The settings of a property that tries this many cases in each profile.
///
/// Every run tries the same cases, unless `HEGEL_SEED` states another seed. No database is used, so
/// the tests write nothing into the source tree.
#[must_use]
pub fn settings(fast: u64, extended: u64, stress: u64) -> Settings {
    let settings = Settings::new()
        .test_cases(Profile::current().choose(fast, extended, stress))
        .database(None)
        .suppress_health_check([
            HealthCheck::TooSlow,
            HealthCheck::LargeInitialTestCase,
            HealthCheck::TestCasesTooLarge,
        ]);
    if env::var_os("HEGEL_SEED").is_some() {
        settings
    } else {
        settings.seed(Some(1))
    }
}
