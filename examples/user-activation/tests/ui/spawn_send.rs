use tokio::runtime::Runtime;
use user_activation::{Env, InMemoryDatabase, RecordingMailer, activate_user};

fn main() {
    let env = Env {
        database: InMemoryDatabase::default(),
        mailer: RecordingMailer::default(),
    };
    let result = Runtime::new()
        .unwrap()
        .block_on(async { tokio::spawn(activate_user(42).provide(env).run()).await });
    assert!(result.unwrap().is_err());
}
