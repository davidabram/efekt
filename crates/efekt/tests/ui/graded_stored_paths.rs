//! Leaves out something that happens between an operation and the end of a function.
//!
//! Each function has the contract that would be right if the checker forgot the effects of one way, or
//! if it relied on an outcome where nothing is known about it.

use efekt::{effect, service};

pub struct Read;
pub struct Write;

#[service]
pub trait Store {
    #[emits(Read)]
    async fn read(&self) -> Result<u32, ()>;

    #[emits(Write)]
    async fn write(&self) -> Result<u32, ()>;

    #[emits()]
    fn decide(&self) -> bool;
}

/// Writes only if it fails.
#[effect]
#[requires(Store)]
#[effects(on_ok(), on_err(Write = exactly(1)))]
pub async fn attempt() -> Result<u32, ()> {
    if env.store().decide() {
        return Ok(1);
    }
    let _ = env.store().write().await;
    Err(())
}

/// Writes only if it succeeds.
#[effect]
#[requires(Store)]
#[effects(on_ok(Write = exactly(1)), on_err())]
pub async fn save() -> Result<u32, ()> {
    if env.store().decide() {
        return Err(());
    }
    let _ = env.store().write().await;
    Ok(1)
}

/// Nobody knows the outcome.
fn compute() -> Result<u32, ()> {
    Err(())
}

/// The function never returns after these operations, but they happen.
mod endless {
    use super::{HasStore, Read, Store, Write, attempt, effect, save};

    #[effect]
    #[requires(Store)]
    #[effects(on_ok(Write = exactly(0)), on_err(Write = exactly(0)))]
    pub async fn after_a_success() -> Result<u32, ()> {
        match save().await {
            Ok(_) => loop {},
            Err(()) => Ok(1),
        }
    }

    #[effect]
    #[requires(Store)]
    #[effects(on_ok(Write = exactly(0)), on_err(Write = exactly(0)))]
    pub async fn after_an_error() -> Result<u32, ()> {
        match attempt().await {
            Ok(value) => Ok(value),
            Err(()) => panic!(),
        }
    }

    #[effect]
    #[requires(Store)]
    #[effects(on_ok(Read = at_most(1)), on_err(Read = at_most(1)))]
    pub async fn with_open_results() -> Result<u32, ()> {
        let first = env.store().read().await;
        let second = env.store().read().await;
        if first.is_ok() || second.is_ok() {
            loop {}
        }
        panic!()
    }

    #[effect]
    #[requires(Store)]
    #[effects(on_ok(Read = at_most(1)), on_err(Read = at_most(1)))]
    pub async fn if_the_second_result_is_ignored() -> Result<u32, ()> {
        let first = env.store().read().await;
        if env.store().decide() {
            let _ = env.store().read().await;
            unreachable!();
        }
        first
    }
}

/// The second operation follows after a place where several ways meet.
mod joined {
    use super::{HasStore, Read, Store, Write, attempt, effect, save};

    #[effect]
    #[requires(Store)]
    #[effects(on_ok(Read = exactly(1), Write = at_most(1)), on_err(Read = exactly(1), Write = at_most(1)))]
    pub async fn after_the_last_condition() -> Result<u32, ()> {
        let result = env.store().read().await;
        while let Ok(_) = attempt().await
            && result.is_ok()
        {}
        let _ = env.store().write().await;
        result
    }

    #[effect]
    #[requires(Store)]
    #[effects(on_ok(Read = exactly(1), Write = at_most(1)), on_err(Read = exactly(1), Write = at_most(1)))]
    pub async fn after_a_block() -> Result<u32, ()> {
        let result = env.store().read().await;
        'block: {
            if env.store().decide() {
                break 'block;
            }
            if result.is_ok() {
                let _ = env.store().write().await;
            }
        }
        let _ = env.store().write().await;
        result
    }

    #[effect]
    #[requires(Store)]
    #[effects(on_ok(Read = exactly(1), Write = at_most(1)), on_err(Read = exactly(1), Write = at_most(1)))]
    pub async fn after_a_jump() -> Result<u32, ()> {
        let result = env.store().read().await;
        'block: {
            if env.store().decide() {
                if result.is_ok() {
                    let _ = env.store().write().await;
                }
                break 'block;
            }
        }
        let _ = env.store().write().await;
        result
    }

    #[effect]
    #[requires(Store)]
    #[effects(on_ok(Read = exactly(1), Write = at_most(1)), on_err(Read = exactly(1), Write = at_most(1)))]
    pub async fn after_an_iteration() -> Result<u32, ()> {
        let result = env.store().read().await;
        for _ in 0..2 {
            if result.is_ok() {
                let _ = env.store().write().await;
            }
        }
        result
    }

    #[effect]
    #[requires(Store)]
    #[effects(on_ok(Read = at_most(1), Write = at_most(1)), on_err(Read = at_most(1), Write = at_most(1)))]
    pub async fn after_a_way_with_its_own_effects() -> Result<u32, ()> {
        let result = if env.store().decide() {
            let result = env.store().read().await;
            let _ = env.store().write().await;
            result
        } else {
            Err(())
        };
        let _ = env.store().write().await;
        result
    }

    #[effect]
    #[requires(Store)]
    #[effects(on_ok(Write = at_most(1)), on_err(Write = at_most(1)))]
    pub async fn after_a_way_with_the_opposite_outcome() -> Result<u32, ()> {
        let result = attempt().await;
        let opposite = match result {
            Ok(_) => Err(()),
            Err(()) => Ok(1),
        };
        let chosen = if env.store().decide() {
            opposite
        } else {
            Err(())
        };
        if chosen.is_ok() {
            let _ = env.store().write().await;
        }
        chosen
    }

    /// The loop knows the outcome, but it does not write once more because of that.
    #[effect]
    #[requires(Store)]
    #[effects(on_ok(Write = exactly(2)), on_err())]
    pub async fn after_a_loop() -> Result<u32, ()> {
        let result = save().await;
        loop {
            if result.is_err() {
                return result;
            }
            break;
        }
        result
    }

    /// The result is not used any more, but its operation has happened.
    #[effect]
    #[requires(Store)]
    #[effects(on_ok(Read = exactly(1)), on_err(Read = exactly(1)))]
    pub async fn after_the_end_of_a_scope() -> Result<u32, ()> {
        {
            let result = env.store().read().await;
            if result.is_err() {}
        }
        env.store().read().await
    }
}

/// An outcome is known on one way, but not where the last operation follows.
mod known {
    use super::{HasStore, Read, Store, compute, effect};

    #[effect]
    #[requires(Store)]
    #[effects(on_ok(Read = exactly(1)), on_err(Read = exactly(1)))]
    pub async fn in_a_statement_that_is_left_out() -> Result<u32, ()> {
        let result = env.store().read().await;
        #[cfg(any())]
        if result.is_err() {
            return result;
        }
        if result.is_err() {
            return env.store().read().await;
        }
        Ok(1)
    }

    #[effect]
    #[requires(Store)]
    #[effects(on_ok(Read = exactly(1)), on_err(Read = exactly(1)))]
    pub async fn in_an_alternative(value: Option<u32>) -> Result<u32, ()> {
        let result = env.store().read().await;
        let Some(_) = value else {
            return Ok(result?);
        };
        if result.is_err() {
            return env.store().read().await;
        }
        Ok(1)
    }

    #[effect]
    #[requires(Store)]
    #[effects(on_ok(Read = exactly(1)), on_err(Read = exactly(1)))]
    pub async fn in_a_loop(count: u32) -> Result<u32, ()> {
        let result = env.store().read().await;
        for _ in 0..count {
            if result.is_err() {
                return result;
            }
        }
        if result.is_err() {
            return env.store().read().await;
        }
        Ok(1)
    }

    /// Only one of the branches excludes that both operations fail.
    #[effect]
    #[requires(Store)]
    #[effects(on_ok(Read = exactly(2)), on_err(Read = exactly(2)))]
    pub async fn in_a_branch() -> Result<u32, ()> {
        let first = env.store().read().await;
        let second = env.store().read().await;
        if env.store().decide() {
            if first.is_err() && second.is_err() {
                return first;
            }
        }
        if first.is_err() && second.is_err() {
            return env.store().read().await;
        }
        Ok(1)
    }

    /// One of the values is a success, and nothing is known about the other one.
    #[effect]
    #[requires(Store)]
    #[effects(on_ok(Read = exactly(1)), on_err(Read = exactly(1)))]
    pub async fn for_a_part_of_the_values() -> Result<u32, ()> {
        let _ = env.store().read().await;
        let result = if env.store().decide() {
            Ok(1)
        } else {
            compute()
        };
        if result.is_err() {
            return env.store().read().await;
        }
        result
    }
}

fn main() {}
