//! Compares the contracts with what the workflows do for lengths on both sides of each limit.

use pollster::block_on;
use records::{Error, PAGE, User};
use workflows::Env;
use workflows::counter::Counter;
use workflows::windows::{
    load_in_groups, load_older, load_overview, next_page, open_orders, sync_page,
};

/// Runs a workflow that succeeds, and returns what it did.
macro_rules! counts {
    ($call:expr) => {{
        let env = Env::<Counter>::default();
        assert!(block_on($call.run_with(&env)).is_ok());
        env.services.counts()
    }};
}

const USER: User = User {
    id: 7,
    is_subscribed: true,
};

#[test]
fn limits_apply_to_every_length() {
    for length in 0..=2 * PAGE as u64 + 2 {
        let ids: Vec<u64> = (1..=length).collect();
        let length = ids.len();
        let page = length.min(PAGE);
        let next = length.saturating_sub(PAGE).min(PAGE);
        assert_eq!(counts!(next_page(&ids)), [0, next, 0, 0]);
        assert_eq!(counts!(load_in_groups(&ids)), [length, 0, 0, 0]);
        assert_eq!(counts!(load_overview(&ids, &[1, 2])), [0, page + 2, 0, 0]);
        let older = length.saturating_sub(1).min(PAGE);
        assert_eq!(counts!(load_older(&ids)), [0, older, 0, 0]);
        assert_eq!(counts!(sync_page(&USER, &ids)), [0, page, 2 * page, 1]);
        let orders = length.min(10);
        assert_eq!(counts!(open_orders(&ids)), [length, 0, orders, 0]);
    }
}

#[test]
fn an_error_ends_a_page() {
    let env = Env::<Counter>::default();
    let result = block_on(sync_page(&USER, &[1, 404, 3]).run_with(&env));
    assert_eq!(result, Err(Error::NotFound(404)));
    assert_eq!(env.services.counts(), [0, 2, 2, 0]);
}
