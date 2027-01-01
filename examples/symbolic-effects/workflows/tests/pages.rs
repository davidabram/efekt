//! Compares the contracts with what the workflows do for lengths around the size of a page.

use pollster::block_on;
use records::Error;
use workflows::Env;
use workflows::counter::Counter;
use workflows::pages::{
    PAGE, first_page, load_ends_first, load_latest_last, load_team, preview, refresh_first,
    second_page,
};

/// Runs a workflow that succeeds, and returns what it did.
macro_rules! counts {
    ($call:expr) => {{
        let env = Env::<Counter>::default();
        assert!(block_on($call.run_with(&env)).is_ok());
        env.services.counts()
    }};
}

#[test]
fn every_length_has_its_number_of_operations() {
    for length in [0, 1, 2, 3, 4, 9, 10, 11, 19, 20, 21, 40] {
        let ids: Vec<u64> = (1..=length).collect();
        let length = ids.len();
        assert_eq!(counts!(first_page(&ids)), [0, length.min(PAGE), 0, 0]);
        let second = length.saturating_sub(PAGE).min(PAGE);
        assert_eq!(counts!(second_page(&ids)), [0, second, 0, 0]);
        assert_eq!(counts!(load_latest_last(&ids)), [length, 0, 0, 0]);
        assert_eq!(counts!(refresh_first(&ids, true)), [length.min(1), 0, 0, 0]);
        assert_eq!(counts!(refresh_first(&ids, false)), [0; 4]);
        assert_eq!(counts!(preview(&ids)), [length.min(3), 0, 0, 0]);
        assert_eq!(counts!(load_ends_first(&ids)), [length, 0, 0, 0]);
        assert_eq!(counts!(load_team(&ids)), [length, 0, 0, 0]);
    }
}

#[test]
fn an_error_ends_a_workflow_before_its_budget_is_used_up() {
    let env = Env::<Counter>::default();
    let users = block_on(load_team(&[1, 404, 3]).run_with(&env));
    assert_eq!(users, Err(Error::NotFound(404)));
    assert_eq!(env.services.counts(), [2, 0, 0, 0]);
}
