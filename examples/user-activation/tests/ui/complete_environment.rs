use user_activation::{Env, InMemoryDatabase, RecordingMailer, activate_user};

fn main() {
    let env = Env {
        database: InMemoryDatabase::default(),
        mailer: RecordingMailer::default(),
    };
    let _ = activate_user(42).provide(env).run();
}
