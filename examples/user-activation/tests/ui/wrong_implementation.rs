use user_activation::{Env, InMemoryDatabase, activate_user};

fn main() {
    let env = Env {
        database: InMemoryDatabase::default(),
        mailer: InMemoryDatabase::default(),
    };
    let _ = activate_user(42).provide(env).run();
}
