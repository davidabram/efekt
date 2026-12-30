//! Runs the workflow from a third crate, with services that the workflow does not know.

use std::cell::Cell;

use efekt::{Computation, Effect, Environment, effect, service};
use pollster::block_on;
use user_activation::{
    ActivationError, Database, DatabaseError, Env, HasDatabase, HasMailer, InMemoryDatabase,
    Mailer, MailerError, RecordingMailer, User, activate_user, activate_user_then, load_user,
};

fn user(active: bool) -> User {
    User {
        id: 42,
        email: "ada@example.com".to_owned(),
        active,
    }
}

fn env(active: bool) -> Env<InMemoryDatabase, RecordingMailer> {
    Env {
        database: InMemoryDatabase::new([user(active)]),
        mailer: RecordingMailer::default(),
    }
}

struct RejectingMailer;

impl Mailer for RejectingMailer {
    async fn send_welcome(&self, user: &User) -> Result<(), MailerError> {
        Err(MailerError::Rejected(user.email.clone()))
    }
}

struct FailingDatabase;

impl Database for FailingDatabase {
    async fn find_user(&self, id: u64) -> Result<User, DatabaseError> {
        Ok(User { id, ..user(false) })
    }

    async fn save_user(&self, user: &User) -> Result<(), DatabaseError> {
        Err(DatabaseError::NotFound(user.id))
    }
}

#[service]
trait Audit {
    fn record(&self);
}

impl Audit for Cell<usize> {
    fn record(&self) {
        self.update(|count| count + 1);
    }
}

#[derive(Environment)]
struct AuditedEnv {
    #[provides(Database)]
    database: InMemoryDatabase,
    #[provides(Mailer)]
    mailer: RecordingMailer,
    #[provides(Audit)]
    records: Cell<usize>,
}

fn audit<R: HasAudit>() -> Effect<impl Computation<R, Output = (), Error = ActivationError>> {
    Effect::from_env(async |env: &R| {
        env.audit().record();
        Ok(())
    })
}

#[effect]
#[requires(Database, Mailer, Audit)]
async fn audited_activation(id: u64) -> Result<User, ActivationError> {
    let (user, ()) = activate_user_then(id, audit()).await?;
    Ok(user)
}

#[derive(Debug, PartialEq)]
enum RegistrationError {
    Taken(u64),
    Activation(ActivationError),
}

impl From<ActivationError> for RegistrationError {
    fn from(error: ActivationError) -> Self {
        Self::Activation(error)
    }
}

#[effect]
#[requires(Database, Mailer, Audit)]
async fn register(id: u64) -> Result<User, RegistrationError> {
    if load_user(id).await.is_ok_and(|user| user.active) {
        return Err(RegistrationError::Taken(id));
    }
    let user = activate_user(id).await?;
    audit().await?;
    Ok(user)
}

fn audited_env() -> AuditedEnv {
    let Env { database, mailer } = env(false);
    AuditedEnv {
        database,
        mailer,
        records: Cell::new(0),
    }
}

#[test]
fn activation_saves_the_user_and_sends_one_message() {
    let env = env(false);

    assert_eq!(block_on(activate_user(42).run_with(&env)), Ok(user(true)));
    assert!(env.database.is_active(42));
    assert_eq!(env.mailer.recipients(), ["ada@example.com"]);
}

#[test]
fn constructing_the_workflow_uses_no_service() {
    let env = env(false);

    let future = activate_user(42).run_with(&env);
    assert_eq!(env.database.operations(), 0);

    assert_eq!(block_on(future), Ok(user(true)));
    assert_eq!(env.database.operations(), 2);
}

#[test]
fn the_workflow_can_own_its_environment() {
    let program = activate_user(42).provide(env(false));

    assert_eq!(block_on(program.run()), Ok(user(true)));
}

#[test]
fn a_missing_user_stops_the_workflow() {
    let env = env(false);

    assert_eq!(
        block_on(activate_user(7).run_with(&env)),
        Err(ActivationError::Database(DatabaseError::NotFound(7))),
    );
    assert_eq!(env.database.operations(), 1);
    assert_eq!(env.mailer.recipients(), [] as [&str; 0]);
}

#[test]
fn an_active_user_is_neither_saved_nor_welcomed() {
    let env = env(true);

    assert_eq!(
        block_on(activate_user(42).run_with(&env)),
        Err(ActivationError::AlreadyActive(42)),
    );
    assert_eq!(env.database.operations(), 1);
    assert_eq!(env.mailer.recipients(), [] as [&str; 0]);
}

#[test]
fn a_substituted_database_can_fail() {
    let env = Env {
        database: FailingDatabase,
        mailer: RecordingMailer::default(),
    };

    assert_eq!(
        block_on(activate_user(42).run_with(&env)),
        Err(ActivationError::Database(DatabaseError::NotFound(42))),
    );
    assert_eq!(env.mailer.recipients(), [] as [&str; 0]);
}

#[test]
fn a_substituted_mailer_can_fail() {
    let env = Env {
        database: InMemoryDatabase::new([user(false)]),
        mailer: RejectingMailer,
    };

    assert_eq!(
        block_on(activate_user(42).run_with(&env)),
        Err(ActivationError::Mailer(MailerError::Rejected(
            "ada@example.com".to_owned()
        ))),
    );
    assert!(env.database.is_active(42));
}

#[test]
fn an_effect_argument_keeps_its_own_requirements() {
    let env = audited_env();

    assert_eq!(
        block_on(audited_activation(42).run_with(&env)),
        Ok(user(true))
    );
    assert_eq!(env.records.get(), 1);
}

#[test]
fn an_effect_argument_does_not_run_after_a_failure() {
    let env = audited_env();

    assert_eq!(
        block_on(audited_activation(7).run_with(&env)),
        Err(ActivationError::Database(DatabaseError::NotFound(7))),
    );
    assert_eq!(env.records.get(), 0);
}

#[test]
fn another_crate_can_compose_effectful_functions() {
    let env = audited_env();

    assert_eq!(block_on(register(42).run_with(&env)), Ok(user(true)));
    assert_eq!(env.records.get(), 1);
    assert_eq!(
        block_on(register(42).run_with(&env)),
        Err(RegistrationError::Taken(42)),
    );
    assert_eq!(
        block_on(register(7).run_with(&env)),
        Err(RegistrationError::Activation(ActivationError::Database(
            DatabaseError::NotFound(7)
        ))),
    );
    assert_eq!(env.records.get(), 1);
}
