//! Runs the activation workflow on a multithreaded executor and on a local one.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use user_activation::{
    Env, InMemoryDatabase, Mailer, MailerError, RecordingMailer, User, activate_user,
};

struct LocalMailer(Rc<RefCell<Vec<String>>>);

impl Mailer for LocalMailer {
    async fn send_welcome(&self, user: &User) -> Result<(), MailerError> {
        self.0.borrow_mut().push(user.email.clone());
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

async fn multithreaded() -> Result<(), tokio::task::JoinError> {
    println!("owned environment on tokio::spawn");
    let program = activate_user(42).provide(Env {
        database: database(),
        mailer: RecordingMailer::default(),
    });
    println!("  result: {:?}", tokio::spawn(program.run()).await?);

    println!("shared environment on tokio::spawn");
    let env = Arc::new(Env {
        database: database(),
        mailer: RecordingMailer::default(),
    });
    let program = activate_user(42);
    println!(
        "  operations after construction: {}",
        env.database.operations()
    );
    let found = tokio::spawn(program.run_with(Arc::clone(&env)));
    println!("  result: {:?}", found.await?);
    let missing = tokio::spawn(activate_user(7).run_with(Arc::clone(&env)));
    println!("  missing user: {:?}", missing.await?);
    println!("  recipients: {:?}", env.mailer.recipients());

    Ok(())
}

async fn local() {
    println!("local environment on a single thread");
    let recipients = Rc::default();
    let program = activate_user(42).provide(Env {
        database: database(),
        mailer: LocalMailer(Rc::clone(&recipients)),
    });
    println!("  result: {:?}", program.run().await);
    println!("  recipients: {:?}", recipients.borrow());
}

fn main() -> std::io::Result<()> {
    tokio::runtime::Runtime::new()?.block_on(multithreaded())?;
    pollster::block_on(local());
    Ok(())
}
