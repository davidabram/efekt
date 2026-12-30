//! Declares every supported form of a graded function and service without causing a warning.

#![deny(warnings, missing_docs, unreachable_pub, clippy::pedantic)]

use std::fmt::Display;

use efekt::{Environment, effect, service, untracked};
use pollster::block_on;

struct Read;
struct Email;
enum Audit {}

/// Labels in a nested module, some of which have parameters.
pub mod labels {
    use std::marker::PhantomData;

    /// Reading a value of the type `T`.
    pub struct Load<T: ?Sized>(PhantomData<T>);
}

#[service(send)]
trait Database {
    type User: Display + Send;

    #[emits(Read)]
    async fn find_user(&self, id: u64) -> Result<Self::User, String>;

    /// Has a documentation comment, a pattern and a default body.
    #[emits(Read = 2, labels::Load<Self::User> = at_most(1))]
    async fn find_pair(&self, (first, second): (u64, u64)) -> Result<[Self::User; 2], String> {
        Ok([self.find_user(first).await?, self.find_user(second).await?])
    }

    #[emits(Audit = between(0, 1))]
    fn log<'a, T: Display + Sync>(&'a self, entry: &'a T) -> impl Future<Output = usize> + Send
    where
        T: ?Sized;

    #[emits()]
    fn name(&self) -> &str {
        "database"
    }

    #[emits(labels::Load<str> = unlimited)]
    async fn convert<T>(&self, value: T) -> u64
    where
        T: Into<u64> + Send,
    {
        value.into()
    }

    fn is_open(&self) -> bool {
        true
    }

    fn close(self)
    where
        Self: Sized,
    {
    }
}

#[service(accessor = "outbox")]
trait Mailer {
    #[emits(Email)]
    async fn send(self: &Self, #[cfg(any())] missing: u8, #[cfg(all())] text: &str);
}

#[service]
trait Clock {
    async fn now(&self) -> u64;
}

struct Memory;

impl Database for Memory {
    type User = String;

    async fn find_user(&self, id: u64) -> Result<String, String> {
        (id > 0)
            .then(|| format!("user {id}"))
            .ok_or_else(|| "missing".to_owned())
    }

    async fn log<T: Display + Sync + ?Sized>(&self, entry: &T) -> usize {
        entry.to_string().len()
    }
}

impl Mailer for Memory {
    async fn send(&self, text: &str) {
        assert!(!text.is_empty());
    }
}

impl Clock for Memory {
    async fn now(&self) -> u64 {
        7
    }
}

#[derive(Environment)]
struct App {
    #[provides(Database, Mailer, Clock)]
    memory: Memory,
}

#[effect]
#[requires(Database)]
#[effects(Read = exactly(1))]
async fn generic<'a, T, const N: usize>(
    id: T,
    names: [&'a str; N],
) -> Result<(String, &'a str), String>
where
    T: Into<u64>,
{
    let user = env.database().find_user(id.into()).await?;
    Ok((user.to_string(), names.first().copied().unwrap_or_default()))
}

type User<R> = <<R as HasDatabase>::Database as Database>::User;

#[effect(env = "context: R")]
#[effects(Read = exactly(2), labels::Load<User<R>> = at_most(1))]
#[requires(Database)]
#[must_use]
#[inline]
async fn renamed_environment<R>(env: (u64, u64)) -> Result<usize, String> {
    let users = context.database().find_pair(env).await?;
    Ok(users.len())
}

#[effect]
#[requires(Database, Mailer, Clock)]
#[effects(Audit = at_most(4))]
#[effects(Email = between(1, 2), Read = unlimited, labels::Load<str> = at_least(0))]
async fn everything(ids: &[u64], fail: bool) -> Result<(u64, usize), String> {
    struct Total(u64);

    impl Total {
        fn add(&mut self, value: u64) {
            self.0 += value;
        }
    }

    let mut total = Total(0);
    let mut failure = None;
    let database = env.database();
    'ids: for (index, id) in ids.iter().enumerate() {
        #[cfg(any())]
        missing(index).await;
        #[cfg(all())]
        untracked(std::future::ready(index)).await;
        match database.find_user(*id).await {
            #[cfg(any())]
            Ok(user) => missing(user).await,
            Ok(user) if user.to_string().is_empty() => continue 'ids,
            Ok(user) => total.add(user.to_string().len() as u64),
            Err(_) if index > 10 => break,
            Err(error) if fail => {
                failure = Some(error);
                break 'ids;
            }
            Err(_) => {}
        }
    }
    if let Some(error) = failure {
        env.outbox().send(&error).await;
        return Err(error);
    }
    let lengths = [database.log("a").await, database.log(&1).await];
    total.0 += database.convert(total.0 as u32).await;
    let logged = Logged {
        first: database.log("b").await,
        ..Logged::from(lengths)
    };
    env.outbox().send(database.name()).await;
    let length = async { logged.first + logged.second };
    let length = untracked(length).await;
    if let Some(last) = ids.last()
        && *last > 100
    {
        let length = database.log(last).await;
        debug_assert_ne!(length, 0, "{last}");
    }
    Ok((total.0, length))
}

struct Logged {
    first: usize,
    second: usize,
}

impl From<[usize; 2]> for Logged {
    fn from([first, second]: [usize; 2]) -> Self {
        Self { first, second }
    }
}

mod aliased {
    use efekt::effect;

    use super::Read;

    type Result<T, E = &'static str> = core::result::Result<T, E>;

    /// Needs a service without `#[emits]` for an effect that it awaits.
    #[effect]
    #[requires(super::Clock, super::Database)]
    #[effects(Read = exactly(1))]
    pub(super) async fn aliased() -> Result<usize> {
        super::generic(1_u32, [""])
            .await
            .map_or(Err("failed"), |(user, _)| Ok(user.len()))
    }

    #[effect]
    #[requires(super::Clock)]
    pub(super) async fn ungraded() -> Result<u64> {
        Ok(env.clock().now().await)
    }
}

fn assert_send<T: Send>(value: T) -> T {
    value
}

/// Is generic over the environment, so only the promise of the service makes this `Send`.
fn is_send<R: HasDatabase + Send + Sync>(env: &R) -> impl Future + Send {
    assert_send(renamed_environment((1, 2)).run_with(env))
}

fn main() {
    let app = App { memory: Memory };
    assert_eq!(
        block_on(generic(1_u32, ["a"]).run_with(&app)),
        Ok(("user 1".to_owned(), "a"))
    );
    block_on(is_send(&app));
    assert_eq!(
        block_on(everything(&[1, 2, 0], false).run_with(&app)),
        Ok((24, 2))
    );
    assert_eq!(
        block_on(everything(&[0], true).run_with(&app)),
        Err("missing".to_owned())
    );
    assert_eq!(block_on(aliased::aliased().run_with(&app)), Ok(6));
    assert_eq!(block_on(aliased::ungraded().run_with(&app)), Ok(7));
    assert!(app.memory.is_open());
    app.memory.close();
}
