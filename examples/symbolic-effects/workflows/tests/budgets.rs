//! Compares the contracts with what the workflows do for small lengths.

use pollster::block_on;
use records::{Error, Order};
use workflows::counter::Counter;
use workflows::{Env, load_groups, pay, refresh_orders};

const MISSING: u64 = 404;

#[test]
fn the_numbers_follow_the_lengths() {
    let orders = [1, 2, 3].map(|id| Order { id, is_paid: false });
    for (first, second) in [(0, 0), (0, 3), (3, 0), (1, 2)] {
        let env = Env::<Counter>::default();
        let (admins, guests) = (&[1, 2, 3][..first], &[4, 5, 6][..second]);
        let users = block_on(load_groups(admins, guests).run_with(&env));
        assert_eq!(users.map(|users| users.len()), Ok(2 * first + second));
        assert_eq!(env.services.counts(), [2 * first + second, 0, 0, 0]);

        let env = Env::<Counter>::default();
        let found = block_on(refresh_orders(&orders[..first], guests).run_with(&env));
        assert_eq!(found, Ok(second));
        assert_eq!(env.services.counts(), [0, second, 2 * first, 0]);
    }
}

#[test]
fn an_error_ends_a_workflow_within_its_budget() {
    let env = Env::<Counter>::default();
    let users = block_on(load_groups(&[1], &[2, MISSING, 3]).run_with(&env));
    assert_eq!(users, Err(Error::NotFound(MISSING)));
    assert_eq!(env.services.counts(), [3, 0, 0, 0]);

    let env = Env::<Counter>::default();
    assert_eq!(block_on(pay(1, &[1, 2]).run_with(&env)), Ok(2));
    assert_eq!(env.services.counts(), [1, 2, 2, 3]);

    let env = Env::<Counter>::default();
    let paid = block_on(pay(1, &[1, MISSING, 2]).run_with(&env));
    assert_eq!(paid, Err(Error::NotFound(MISSING)));
    assert_eq!(env.services.counts(), [1, 2, 1, 1]);
}
