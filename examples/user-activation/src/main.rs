//! Runs the activation workflow with two mailers and with a user that does not exist.

use user_activation::{
    Env, InMemoryDatabase, Mailer, MailerError, RecordingMailer, User, activate_user,
};

struct ConsoleMailer;

impl Mailer for ConsoleMailer {
    async fn send_welcome(&self, user: &User) -> Result<(), MailerError> {
        println!("  mail to {}: welcome!", user.email);
        Ok(())
    }
}

fn database() -> InMemoryDatabase {
    InMemoryDatabase::new([User {
        id: 42,
        email: "ada@example.com".to_owned(),
        active: false,
    }])
}

async fn demo() {
    let env = Env {
        database: database(),
        mailer: RecordingMailer::default(),
    };

    println!("recording mailer");
    let program = activate_user(42);
    println!(
        "  operations after construction: {}",
        env.database.operations()
    );
    println!("  result: {:?}", program.run_with(&env).await);
    println!(
        "  operations after execution: {}",
        env.database.operations()
    );
    println!("  recipients: {:?}", env.mailer.recipients());

    println!("missing user");
    println!("  result: {:?}", activate_user(7).run_with(&env).await);
    println!("  recipients: {:?}", env.mailer.recipients());

    println!("console mailer");
    let program = activate_user(42).provide(Env {
        database: database(),
        mailer: ConsoleMailer,
    });
    println!("  result: {:?}", program.run().await);
}

fn main() {
    pollster::block_on(demo());
}
