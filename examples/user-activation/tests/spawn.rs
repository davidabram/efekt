//! Runs the workflow on multithreaded and local Tokio executors, from outside its crate.

use std::rc::Rc;
use std::sync::Arc;
use std::thread::{self, ThreadId};

use efekt::{Effect, Environment, effect, service};
use tokio::runtime::{Builder, Runtime};
use tokio::task::{JoinHandle, LocalSet, yield_now};
use user_activation::{
    ActivationError, Database, DatabaseError, Env, HasDatabase, InMemoryDatabase, Mailer,
    MailerError, RecordingMailer, User, activate_user, activate_user_then, load_user, save_user,
    send_welcome,
};

fn assert_send<T: Send>(value: T) -> T {
    value
}

fn multithreaded() -> Runtime {
    Builder::new_multi_thread()
        .worker_threads(2)
        .build()
        .unwrap()
}

fn user(id: u64, active: bool) -> User {
    User {
        id,
        email: format!("user-{id}@example.com"),
        active,
    }
}

fn env() -> Env<InMemoryDatabase, RecordingMailer> {
    Env {
        database: InMemoryDatabase::new((1..=8).map(|id| user(id, false))),
        mailer: RecordingMailer::default(),
    }
}

struct SuspendingDatabase(InMemoryDatabase);

impl Database for SuspendingDatabase {
    async fn find_user(&self, id: u64) -> Result<User, DatabaseError> {
        yield_now().await;
        self.0.find_user(id).await
    }

    async fn save_user(&self, user: &User) -> Result<(), DatabaseError> {
        yield_now().await;
        self.0.save_user(user).await
    }
}

struct LocalMailer(Rc<RecordingMailer>);

impl Mailer for LocalMailer {
    async fn send_welcome(&self, user: &User) -> Result<(), MailerError> {
        yield_now().await;
        self.0.send_welcome(user).await
    }
}

#[service(send)]
trait Audit {
    async fn record(&self, id: u64) -> ThreadId;
}

struct ThreadAudit;

impl Audit for ThreadAudit {
    async fn record(&self, _: u64) -> ThreadId {
        yield_now().await;
        thread::current().id()
    }
}

#[derive(Environment)]
struct AuditEnv<A> {
    #[provides(Audit)]
    audit: A,
}

#[effect]
#[requires(Audit)]
async fn audit(id: u64) -> Result<ThreadId, ActivationError> {
    Ok(env.audit().record(id).await)
}

#[effect]
#[requires(Audit)]
async fn audit_twice(ids: &[u64; 2]) -> Result<(ThreadId, ThreadId), ActivationError> {
    let first = audit(ids[0]).await?;
    yield_now().await;
    Ok((first, audit(ids[1]).await?))
}

fn spawn_audit<R: HasAudit + Send + Sync + 'static>(
    env: R,
) -> JoinHandle<Result<(ThreadId, ThreadId), ActivationError>> {
    tokio::spawn(audit_twice(&[1, 2]).run_with(env))
}

#[test]
fn every_public_function_yields_a_send_future() {
    let env = env();

    drop(assert_send(load_user(1).run_with(&env)));
    drop(assert_send(save_user(&user(1, true)).run_with(&env)));
    drop(assert_send(send_welcome(&user(1, true)).run_with(&env)));
    drop(assert_send(activate_user(1).run_with(&env)));
    drop(assert_send(
        activate_user_then(1, activate_user(2)).run_with(&env),
    ));
}

#[test]
fn a_spawned_workflow_owns_its_environment() {
    let program = activate_user(1).provide(env());

    let result = multithreaded().block_on(async { tokio::spawn(program.run()).await });

    assert_eq!(result.unwrap(), Ok(user(1, true)));
}

#[test]
fn spawned_workflows_share_an_environment() {
    let env = Arc::new(Env {
        database: SuspendingDatabase(env().database),
        mailer: RecordingMailer::default(),
    });

    multithreaded().block_on(async {
        let tasks: Vec<_> = (1..=9)
            .map(|id| tokio::spawn(activate_user(id).run_with(Arc::clone(&env))))
            .collect();
        for (id, task) in (1..).zip(tasks) {
            let expected = if id == 9 {
                Err(ActivationError::Database(DatabaseError::NotFound(id)))
            } else {
                Ok(user(id, true))
            };
            assert_eq!(task.await.unwrap(), expected);
        }
    });

    assert_eq!(env.mailer.recipients().len(), 8);
}

#[test]
fn a_task_can_borrow_an_environment_that_it_owns() {
    let env = env();

    let result = multithreaded().block_on(async {
        tokio::spawn(async move {
            let result = activate_user(1).run_with(&env).await;
            (result, env.mailer.recipients())
        })
        .await
    });

    assert_eq!(
        result.unwrap(),
        (Ok(user(1, true)), vec!["user-1@example.com".to_owned()]),
    );
}

#[test]
fn generic_code_can_spawn_when_the_service_promises_send() {
    let (first, second) = multithreaded()
        .block_on(async { spawn_audit(AuditEnv { audit: ThreadAudit }).await })
        .unwrap()
        .unwrap();

    assert_ne!(first, thread::current().id());
    assert_ne!(second, thread::current().id());
}

#[test]
fn a_local_service_runs_on_a_local_executor() {
    let mailer = Rc::new(RecordingMailer::default());
    let program = activate_user(1).provide(Env {
        database: SuspendingDatabase(env().database),
        mailer: LocalMailer(Rc::clone(&mailer)),
    });
    let tasks = LocalSet::new();
    let task = tasks.spawn_local(program.run());

    let runtime = Builder::new_current_thread().build().unwrap();
    let result = runtime.block_on(tasks.run_until(task));

    assert_eq!(result.unwrap(), Ok(user(1, true)));
    assert_eq!(mailer.recipients(), ["user-1@example.com"]);
}

#[test]
fn a_local_effect_joins_a_shareable_workflow() {
    let env = env();
    let seen = Rc::new(1);
    let count = Effect::from_env(async move |env: &&Env<InMemoryDatabase, RecordingMailer>| {
        let seen = Rc::clone(&seen);
        yield_now().await;
        env.database()
            .find_user(*seen)
            .await
            .map(|user| user.active)
            .map_err(ActivationError::Database)
    });

    let runtime = Builder::new_current_thread().build().unwrap();
    let result = runtime.block_on(activate_user_then(1, count).run_with(&env));

    assert_eq!(result, Ok((user(1, true), true)));
}
