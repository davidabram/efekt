use std::rc::Rc;

use user_activation::{Env, InMemoryDatabase, Mailer, MailerError, User, activate_user};

struct LocalMailer;

impl Mailer for LocalMailer {
    async fn send_welcome(&self, user: &User) -> Result<(), MailerError> {
        let email = Rc::new(user.email.clone());
        std::future::ready(()).await;
        drop(email);
        Ok(())
    }
}

fn spawn<F>(future: F)
where
    F: Future<Output: Send> + Send + 'static,
{
    tokio::spawn(future);
}

fn main() {
    let env = Env {
        database: InMemoryDatabase::default(),
        mailer: LocalMailer,
    };
    spawn(activate_user(42).provide(env).run());
}
