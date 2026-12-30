//! Checks that `#[service(send)]` promises `Send` to generic code, and only that.

#![deny(warnings)]

use std::cell::RefCell;
use std::rc::Rc;

use efekt::{Computation, Effect, Environment, service};
use pollster::block_on;

struct Record(Rc<RefCell<Vec<&'static str>>>, &'static str);

impl Drop for Record {
    fn drop(&mut self) {
        self.0.borrow_mut().push(self.1);
    }
}

#[service(send)]
trait Database {
    async fn find(&self, id: u64) -> Result<String, String>;

    async fn save(&self, name: &str);

    async fn borrow<'a>(&self, name: &'a str) -> &'a str;

    fn count(&self) -> usize;

    async fn find_pair(
        &self,
        (first, second): (u64, u64),
        mut suffix: String,
    ) -> Result<String, String> {
        let first = self.find(first).await?;
        let second = self.find(second).await?;
        suffix.insert_str(0, &second);
        suffix.insert_str(0, &first);
        Ok(suffix)
    }

    async fn ping(&self) {}
}

#[service]
trait Ignore {
    async fn ignore(&self, _: Record, _named: Record) {
        Record(Rc::default(), "").0.borrow_mut().clear();
    }
}

#[service(send)]
trait IgnoreSend {
    async fn ignore_send(&self, _: SendRecord, _named: SendRecord) {}
}

struct SendRecord(std::sync::mpsc::Sender<&'static str>, &'static str);

impl Drop for SendRecord {
    fn drop(&mut self) {
        self.0.send(self.1).unwrap();
    }
}

struct Names;

impl Database for Names {
    async fn find(&self, id: u64) -> Result<String, String> {
        Ok(format!("user-{id}"))
    }

    async fn save(&self, _: &str) {}

    async fn borrow<'a>(&self, name: &'a str) -> &'a str {
        name
    }

    fn count(&self) -> usize {
        1
    }
}

impl IgnoreSend for Names {}

impl Ignore for Names {}

fn find_twice<R: HasDatabase>(
    id: u64,
) -> Effect<impl Computation<R, Output = String, Error = String>> {
    Effect::from_env(async move |env: &R| {
        let database = env.database();
        let name = database.find(id).await?;
        database.save(&name).await;
        database.ping().await;
        database
            .find_pair((id, id), database.borrow("!").await.to_owned())
            .await
    })
}

fn assert_send<T: Send>(value: T) -> T {
    value
}

fn generic<R: HasDatabase + Send + Sync>(
    env: R,
) -> impl Future<Output = Result<String, String>> + Send {
    assert_send(find_twice(1).and_then(|_| find_twice(2)).run_with(env))
}

#[derive(Environment)]
struct App<D> {
    #[provides(Database)]
    database: D,
}

fn main() {
    let app = App { database: Names };
    assert_eq!(app.database().count(), 1);
    assert_eq!(block_on(generic(&app)), Ok("user-2user-2!".to_owned()));

    let dropped = Rc::default();
    let record = |name| Record(Rc::clone(&dropped), name);
    let future = Names.ignore(record("anonymous"), record("named"));
    assert!(dropped.borrow().is_empty());
    block_on(future);
    let local = dropped.take();

    let (sender, receiver) = std::sync::mpsc::channel();
    let record = |name| SendRecord(sender.clone(), name);
    let future = Names.ignore_send(record("anonymous"), record("named"));
    assert_eq!(receiver.try_iter().count(), 0);
    block_on(future);
    assert_eq!(receiver.try_iter().collect::<Vec<_>>(), local);
}
