use user_activation::{Env, InMemoryDatabase, RecordingMailer, activate_user};

fn spawn<F>(future: F)
where
    F: Future<Output: Send> + Send + 'static,
{
    tokio::spawn(future);
}

fn main() {
    let env = Env {
        database: InMemoryDatabase::default(),
        mailer: RecordingMailer::default(),
    };
    spawn(activate_user(42).run_with(&env));
}
