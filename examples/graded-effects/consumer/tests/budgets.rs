//! Compares the contracts of other crates with what their functions do on a multithreaded executor.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use application::Env;
use application::services::{Database, Mailer, ServiceError, User};
use tokio::runtime::Runtime;

#[derive(Default)]
struct Counts {
    reads: AtomicUsize,
    writes: AtomicUsize,
    emails: AtomicUsize,
}

impl Counts {
    fn take(&self) -> [usize; 3] {
        [&self.reads, &self.writes, &self.emails].map(|count| count.swap(0, Ordering::Relaxed))
    }
}

/// Fails for a while, and suspends before each answer.
#[derive(Clone, Default)]
struct Unreliable {
    counts: Arc<Counts>,
    failures: usize,
}

impl Unreliable {
    async fn answer<T>(&self, count: &AtomicUsize, value: T) -> Result<T, ServiceError> {
        let previous = count.fetch_add(1, Ordering::Relaxed);
        tokio::task::yield_now().await;
        if previous < self.failures {
            Err(ServiceError::Unavailable)
        } else {
            Ok(value)
        }
    }
}

impl Database for Unreliable {
    async fn find_user(&self, id: u64) -> Result<User, ServiceError> {
        let active = id == 0;
        self.answer(&self.counts.reads, User { id, active }).await
    }

    async fn save_user(&self, _: &User) -> Result<(), ServiceError> {
        self.answer(&self.counts.writes, ()).await
    }

    async fn count_changes(&self, _: u64) -> Result<usize, ServiceError> {
        Ok(0)
    }

    async fn clean_up(&self) -> Result<(), ServiceError> {
        Ok(())
    }
}

impl Mailer for Unreliable {
    async fn send_welcome(&self, _: &User) -> Result<(), ServiceError> {
        self.answer(&self.counts.emails, ()).await
    }
}

#[test]
fn a_spawned_workflow_stays_within_its_budget() {
    let cases = [
        (
            0,
            1,
            Ok(User {
                id: 1,
                active: true,
            }),
            [1, 1, 1],
        ),
        (
            0,
            0,
            Ok(User {
                id: 0,
                active: true,
            }),
            [1, 0, 0],
        ),
        (1, 1, Err(ServiceError::Unavailable), [2, 1, 0]),
        (2, 1, Err(ServiceError::Unavailable), [2, 0, 0]),
    ];
    let runtime = Runtime::new().unwrap();
    for (failures, id, expected, counts) in cases {
        let service = Unreliable {
            failures,
            ..Unreliable::default()
        };
        let env = Arc::new(Env {
            database: service.clone(),
            mailer: service.clone(),
        });
        let task = runtime.spawn(application::activate_user(id).run_with(Arc::clone(&env)));
        assert_eq!(runtime.block_on(task).unwrap(), expected);
        assert_eq!(service.counts.take(), counts);
    }
}

#[test]
fn loops_stay_within_their_budget() {
    let runtime = Runtime::new().unwrap();
    for (failures, loaded, activated, found, counts) in [
        (0, 10, Ok(5), Ok(Some(1)), [[10, 0], [5, 5], [2, 0]]),
        (
            2,
            8,
            Ok(3),
            Err(ServiceError::Unavailable),
            [[10, 0], [5, 5], [1, 0]],
        ),
        (
            5,
            5,
            Ok(0),
            Err(ServiceError::Unavailable),
            [[10, 0], [5, 0], [1, 0]],
        ),
    ] {
        let service = Unreliable {
            failures,
            ..Unreliable::default()
        };
        let env = Arc::new(Env {
            database: service.clone(),
            mailer: (),
        });
        let take = || {
            let [reads, writes, _] = service.counts.take();
            [reads, writes]
        };
        let task = runtime.spawn(application::load_two_batches(1).run_with(Arc::clone(&env)));
        let users = runtime.block_on(task).unwrap().unwrap();
        assert_eq!((users.len(), take()), (loaded, counts[0]));
        let task = runtime.spawn(application::activate_batch(1).run_with(Arc::clone(&env)));
        assert_eq!(runtime.block_on(task).unwrap(), activated);
        assert_eq!(take(), counts[1]);
        let task = runtime.spawn(application::find_inactive().run_with(env));
        assert_eq!(runtime.block_on(task).unwrap(), found);
        assert_eq!(take(), counts[2]);
    }
}

#[test]
fn combinators_stay_within_their_budget() {
    let runtime = Runtime::new().unwrap();
    for (failures, counts) in [(0, [1, 1, 0]), (1, [1, 0, 0])] {
        let service = Unreliable {
            failures,
            ..Unreliable::default()
        };
        let env = Env {
            database: service.clone(),
            mailer: (),
        };
        let task = runtime.spawn(application::copy_user(1, 2).provide(env).run());
        assert_eq!(runtime.block_on(task).unwrap().is_ok(), failures == 0);
        assert_eq!(service.counts.take(), counts);
    }
}

/// Fails at one operation, which is counted from the first one.
#[derive(Clone, Default)]
struct FailsAt {
    counts: Arc<Counts>,
    position: usize,
}

impl FailsAt {
    async fn answer<T>(&self, count: &AtomicUsize, value: T) -> Result<T, ServiceError> {
        count.fetch_add(1, Ordering::Relaxed);
        tokio::task::yield_now().await;
        let [reads, writes] =
            [&self.counts.reads, &self.counts.writes].map(|count| count.load(Ordering::Relaxed));
        if reads + writes == self.position {
            Err(ServiceError::Unavailable)
        } else {
            Ok(value)
        }
    }
}

impl Database for FailsAt {
    async fn find_user(&self, id: u64) -> Result<User, ServiceError> {
        let user = User { id, active: true };
        self.answer(&self.counts.reads, user).await
    }

    async fn save_user(&self, _: &User) -> Result<(), ServiceError> {
        self.answer(&self.counts.writes, ()).await
    }

    async fn count_changes(&self, _: u64) -> Result<usize, ServiceError> {
        Ok(0)
    }

    async fn clean_up(&self) -> Result<(), ServiceError> {
        Ok(())
    }
}

/// Runs a workflow for every operation that can fail, on another thread.
macro_rules! observe {
    ($workflow:expr, $operations:expr) => {{
        let runtime = Runtime::new().unwrap();
        let mut observed = [Vec::new(), Vec::new()];
        for position in 0..=$operations {
            let service = FailsAt {
                position,
                ..FailsAt::default()
            };
            let env = Arc::new(Env {
                database: service.clone(),
                mailer: (),
            });
            let task = runtime.spawn($workflow.run_with(env));
            let failed = runtime.block_on(task).unwrap().is_err();
            let [reads, writes, _] = service.counts.take();
            observed[usize::from(failed)].push((reads, writes));
        }
        observed
    }};
}

#[test]
fn both_outcomes_stay_within_their_budget() {
    use application::strict::{load_all, load_all_in_a_loop, load_first_batch, retry_batch, swap};

    let each = |reads: usize| (1..=reads).map(|read| (read, 0)).collect::<Vec<_>>();
    assert_eq!(observe!(load_first_batch(), 4), [vec![(4, 0)], each(4)]);
    assert_eq!(observe!(load_all(0), 12), [vec![(12, 0)], each(12)]);
    assert_eq!(
        observe!(load_all_in_a_loop(0), 12),
        [vec![(12, 0)], each(12)]
    );
    assert_eq!(
        observe!(swap(1, 2), 4),
        [vec![(2, 2)], vec![(1, 0), (2, 0), (2, 1), (2, 2)]],
    );
    assert_eq!(
        observe!(retry_batch(0), 4),
        [vec![(4, 0), (5, 0), (6, 0), (7, 0), (8, 0)], vec![]],
    );
}

/// The results are in variables while the workflow is suspended, and it still runs on other threads.
#[test]
fn workflows_that_store_results_stay_within_their_budget() {
    use application::strict::{
        load_and_always_save, load_and_compare, load_and_save, load_or_save,
    };

    const USER: &User = &User {
        id: 9,
        active: true,
    };
    let written = |reads: usize| (1..=reads).map(|read| (read, 1)).collect::<Vec<_>>();
    assert_eq!(
        observe!(load_and_save(0, USER), 5),
        [vec![(4, 1), (4, 1)], written(4)],
    );
    let failures = [
        (5, 0),
        (6, 0),
        (7, 0),
        (8, 0),
        (5, 0),
        (6, 0),
        (7, 0),
        (8, 0),
        (8, 1),
    ];
    assert_eq!(
        observe!(load_and_compare(USER), 9),
        [vec![(8, 1)], failures.to_vec()],
    );
    let failures = [(5, 1), (6, 1), (3, 0), (4, 0), (5, 0), (6, 0)];
    assert_eq!(
        observe!(load_or_save(USER), 6),
        [vec![(6, 0)], failures.to_vec()],
    );
    assert_eq!(
        observe!(load_and_always_save(USER), 3),
        [vec![(2, 1), (2, 1)], vec![(1, 1), (2, 1)]],
    );
}
