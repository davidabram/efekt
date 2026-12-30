//! Runs effectful functions that await other effects and futures.

mod common;

use std::cell::RefCell;
use std::convert::Infallible;
use std::fmt::Write;
use std::future::{pending, poll_fn, ready};
use std::pin::Pin;
use std::task::Poll;

use common::{Guard, Log, observe};
use efekt::{Computation, Effect, Environment, effect, service};
use pollster::block_on;

#[service]
trait Store {
    async fn load(&self, id: u64) -> Result<String, StoreError>;

    async fn save(&self, id: u64, name: &str) -> Result<(), StoreError>;
}

#[service]
trait Journal {
    async fn record(&self, entry: String) -> Result<(), JournalError>;
}

#[derive(Debug, PartialEq)]
struct StoreError(u64);

#[derive(Debug, PartialEq)]
struct JournalError;

#[derive(Debug, PartialEq)]
enum RenameError {
    Unchanged,
    Store(StoreError),
    Journal(JournalError),
}

impl From<StoreError> for RenameError {
    fn from(error: StoreError) -> Self {
        Self::Store(error)
    }
}

impl From<JournalError> for RenameError {
    fn from(error: JournalError) -> Self {
        Self::Journal(error)
    }
}

/// Records every call. It is neither `Clone` nor `Send`.
#[derive(Default)]
struct Calls(RefCell<Vec<String>>);

impl Calls {
    async fn push(&self, call: String) {
        yield_now().await;
        self.0.borrow_mut().push(call);
    }
}

impl Store for Calls {
    async fn load(&self, id: u64) -> Result<String, StoreError> {
        self.push(format!("load {id}")).await;
        if id == 0 {
            return Err(StoreError(id));
        }
        Ok(format!("name {id}"))
    }

    async fn save(&self, id: u64, name: &str) -> Result<(), StoreError> {
        self.push(format!("save {id} {name}")).await;
        Ok(())
    }
}

impl Journal for Calls {
    async fn record(&self, entry: String) -> Result<(), JournalError> {
        self.push(format!("record {entry}")).await;
        if entry.is_empty() {
            return Err(JournalError);
        }
        Ok(())
    }
}

#[derive(Default, Environment)]
struct App {
    #[provides(Store, Journal)]
    calls: Calls,
}

impl App {
    fn calls(&self) -> Vec<String> {
        self.calls.0.take()
    }
}

async fn yield_now() {
    let mut yielded = false;
    poll_fn(|cx| {
        if yielded {
            return Poll::Ready(());
        }
        yielded = true;
        cx.waker().wake_by_ref();
        Poll::Pending
    })
    .await;
}

#[effect]
#[requires(Store)]
async fn load(id: u64) -> Result<String, StoreError> {
    env.store().load(id).await
}

#[effect]
#[requires(Journal)]
async fn record(entry: &str) -> Result<(), JournalError> {
    env.journal().record(entry.to_owned()).await
}

#[effect]
#[requires(Store, Journal)]
async fn rename(id: u64, name: &str) -> Result<String, RenameError> {
    let previous = load(id).await?;
    if previous == name {
        return Err(RenameError::Unchanged);
    }
    yield_now().await;
    env.store().save(id, name).await?;
    record(name).await?;
    Ok(previous)
}

#[test]
fn nested_effects_run_in_order_in_the_same_environment() {
    let app = App::default();
    let future = rename(1, "efekt").run_with(&app);
    assert_eq!(app.calls(), Vec::<String>::new());

    assert_eq!(block_on(future), Ok("name 1".to_owned()));
    assert_eq!(app.calls(), ["load 1", "save 1 efekt", "record efekt"]);
}

#[test]
fn a_failure_or_an_early_return_skips_the_rest() {
    let app = App::default();

    assert_eq!(
        block_on(rename(0, "efekt").run_with(&app)),
        Err(RenameError::Store(StoreError(0))),
    );
    assert_eq!(app.calls(), ["load 0"]);

    assert_eq!(
        block_on(rename(1, "name 1").run_with(&app)),
        Err(RenameError::Unchanged),
    );
    assert_eq!(app.calls(), ["load 1"]);

    assert_eq!(
        block_on(rename(1, "").run_with(&app)),
        Err(RenameError::Journal(JournalError)),
    );
    assert_eq!(app.calls(), ["load 1", "save 1 ", "record "]);
}

#[test]
fn effects_can_be_awaited_in_loops_branches_and_matches() {
    #[effect]
    #[requires(Store, Journal)]
    async fn load_all(ids: &[u64], strict: bool) -> Result<Vec<String>, RenameError> {
        let mut names = Vec::new();
        for id in ids {
            let name = match load(*id).await {
                Ok(name) => name,
                Err(error) if strict => return Err(error.into()),
                Err(StoreError(_)) => continue,
            };
            names.push(name);
        }
        while let Some(name) = names.pop_if(|name| name == "name 9") {
            record(&name).await?;
        }
        if names.is_empty() {
            names.push(load(1).await?);
        }
        Ok(names)
    }

    let app = App::default();
    let names = |ids: &[u64], strict| block_on(load_all(ids, strict).run_with(&app));

    assert_eq!(names(&[1, 0, 2, 9], false).unwrap(), ["name 1", "name 2"],);
    assert_eq!(
        app.calls(),
        ["load 1", "load 0", "load 2", "load 9", "record name 9"],
    );
    assert_eq!(names(&[0], false).unwrap(), ["name 1"]);
    assert_eq!(app.calls(), ["load 0", "load 1"]);
    assert_eq!(
        names(&[1, 0, 2], true),
        Err(RenameError::Store(StoreError(0))),
    );
    assert_eq!(app.calls(), ["load 1", "load 0"]);
}

#[test]
fn effects_can_be_awaited_in_the_arguments_of_macros() {
    #[effect]
    #[requires(Store)]
    async fn describe() -> Result<String, StoreError> {
        let mut names = vec![load(1).await?, load(2).await?];
        names.truncate(2);
        assert_eq!(names[0], load(1).await?);
        names.extend(vec![load(4).await?; 2]);
        Ok(format!("{} {last}", names.len(), last = load(3).await?))
    }

    let app = App::default();
    assert_eq!(block_on(describe().run_with(&app)).unwrap(), "4 name 3");
    assert_eq!(
        app.calls(),
        ["load 1", "load 2", "load 1", "load 4", "load 3"],
    );
}

#[test]
fn standard_macros_evaluate_effects_like_other_expressions() {
    extern crate alloc;

    #[effect]
    #[requires(Store)]
    async fn describe(text: &mut String) -> Result<Vec<String>, StoreError> {
        assert!(load(1).await? == "name 1");
        assert!(
            !load(2).await?.is_empty(),
            "{} is evaluated only on failure",
            load(0).await?
        );
        ::core::assert_ne!(load(3).await?, "", "{name}", name = load(0).await?);
        debug_assert!(false || load(4).await.is_ok(),);
        std::debug_assert_eq!(load(5).await.as_deref(), Ok("name 5"));
        write!(
            text,
            "{0} {0} {last}",
            load(6).await?,
            last = load(7).await?
        )
        .unwrap();
        let is_long = matches!(
            load(8).await?.as_str(),
            "name 7" | "name 8" if load(9).await?.len() > 100,
        );
        assert!(!is_long && !matches!(load(10).await, Err(StoreError(_)) if load(0).await.is_ok()));
        let mut names = ::std::vec![load(11).await?; 2];
        names.extend(alloc::vec![
            load(12).await?,
            std::format!("{}", load(13).await?)
        ]);
        Ok(names)
    }

    let app = App::default();
    let mut text = String::new();
    let names = block_on(describe(&mut text).run_with(&app)).unwrap();

    assert_eq!(names, ["name 11", "name 11", "name 12", "name 13"]);
    assert_eq!(text, "name 6 name 6 name 7");
    let calls: Vec<_> = (1..=13).map(|id| format!("load {id}")).collect();
    assert_eq!(app.calls(), calls);
}

#[test]
fn assertions_quote_what_the_user_wrote() {
    #[effect]
    #[requires(Store)]
    async fn check(id: u64) -> Result<(), StoreError> {
        assert!(id < 10);
        assert!(id < 5 && load(id).await?.is_empty());
        Ok(())
    }

    let message = |id| {
        let run = || block_on(check(id).run_with(App::default()));
        let panic = std::panic::catch_unwind(run).unwrap_err();
        let formatted = panic.downcast_ref::<String>().cloned();
        let message = formatted.unwrap_or_else(|| (*panic.downcast_ref::<&str>().unwrap()).into());
        message.replace(' ', "")
    };

    assert_eq!(message(10), "assertionfailed:id<10");
    assert_eq!(
        message(1),
        "assertionfailed:id<5&&load(id).await?.is_empty()"
    );
    assert_eq!(message(6), message(1));
    assert_eq!(
        block_on(check(0).run_with(App::default())),
        Err(StoreError(0))
    );
}

#[test]
fn a_macro_with_the_name_of_a_standard_one_receives_what_it_can_parse() {
    macro_rules! vec {
        ($($element:expr),*) => {
            [$($element),*]
        };
    }

    #[effect]
    #[requires(Store)]
    async fn load_two() -> Result<[String; 2], StoreError> {
        Ok(vec![load(1).await?, load(2).await?])
    }

    let names = block_on(load_two().run_with(App::default()));
    assert_eq!(names.unwrap(), ["name 1", "name 2"]);
}

#[test]
fn futures_are_awaited_as_they_are() {
    struct Request(u64);

    impl IntoFuture for Request {
        type Output = u64;
        type IntoFuture = std::future::Ready<u64>;

        fn into_future(self) -> Self::IntoFuture {
            ready(self.0)
        }
    }

    #[effect]
    async fn total(
        mut boxed: Pin<Box<dyn Future<Output = u64>>>,
        generic: impl IntoFuture<Output = u64>,
    ) -> Result<u64, Infallible> {
        let block = async { ready(1).await + 1 };
        let closure = async |number: u64| ready(number).await;
        let defaulted: u64 = ready(Default::default()).await;
        Ok(block.await
            + closure(3).await
            + Request(4).await
            + (&mut boxed).await
            + generic.await
            + defaulted)
    }

    let future = total(Box::pin(ready(5)), Request(6)).run();
    assert_eq!(block_on(future), Ok(2 + 3 + 4 + 5 + 6));
}

#[test]
fn blocks_and_closures_run_effects_in_an_explicit_environment() {
    #[effect]
    #[requires(Store)]
    async fn load_later() -> Result<Vec<String>, StoreError> {
        let block = async { load(2).run_with(env).await };
        let closure = async |id| load(id).run_with(env).await;
        Ok(vec![load(1).await?, block.await?, closure(3).await?])
    }

    let app = App::default();
    let names = block_on(load_later().run_with(&app)).unwrap();
    assert_eq!(names, ["name 1", "name 2", "name 3"]);
}

#[test]
fn handwritten_effects_and_effectful_functions_can_run_each_other() {
    fn handwritten<R: HasStore>(
        id: u64,
    ) -> Effect<impl Computation<R, Output = usize, Error = StoreError>> {
        Effect::from_env(async move |env: &R| {
            let name = load(id).run_with(env).await?;
            Ok(name.len())
        })
    }

    async fn plain<R: HasStore>(env: &R, id: u64) -> Result<usize, StoreError> {
        handwritten(id).run_with(env).await
    }

    #[effect]
    #[requires(Store)]
    async fn combine() -> Result<usize, StoreError> {
        let combined = handwritten(1)
            .and_then(|length| load(length as u64))
            .zip(handwritten(22))
            .map(|(name, length)| name.len() + length)
            .or_else(|_| Effect::succeed(0));
        Ok(combined.await? + plain(env, 333).await?)
    }

    let app = App::default();
    let result = block_on(combine().map(|total| total * 2).run_with(&app));
    assert_eq!(result, Ok(2 * (6 + 7 + 8)));
    assert_eq!(app.calls(), ["load 1", "load 6", "load 22", "load 333"]);
}

#[test]
fn an_effect_can_be_an_argument() {
    #[effect(env = "env: R")]
    #[requires(Journal)]
    async fn recorded<R: Copy, A>(
        name: &str,
        operation: Effect<impl Computation<R, Output = A, Error = StoreError>>,
    ) -> Result<A, RenameError> {
        record(name).await?;
        Ok(operation.run_with(*env).await?)
    }

    let app = App::default();
    let result = block_on(recorded("efekt", load(1)).run_with(&app));
    assert_eq!(result, Ok("name 1".to_owned()));
    assert_eq!(app.calls(), ["record efekt", "load 1"]);
}

#[test]
fn an_effect_can_run_itself() {
    #[effect(env = "env: R")]
    #[requires(Store)]
    async fn countdown<R: Copy>(id: u64) -> Result<u64, StoreError> {
        load(id).await?;
        let rest: Pin<Box<dyn Future<Output = _>>> = Box::pin(countdown(id - 1).run_with(*env));
        rest.await
    }

    let app = App::default();
    let result = block_on(countdown(2).run_with(&app));
    assert_eq!(result, Err(StoreError(0)));
    assert_eq!(app.calls(), ["load 2", "load 1", "load 0"]);
}

#[test]
fn every_kind_of_environment_can_be_shared() {
    let app = App::default();
    block_on(rename(1, "borrowed").run_with(&app)).unwrap();
    assert_eq!(app.calls().len(), 3);

    #[cfg(feature = "alloc")]
    {
        let app = std::rc::Rc::new(App::default());
        block_on(rename(1, "shared").provide(app.clone()).run()).unwrap();
        assert_eq!(app.calls().len(), 3);
    }

    block_on(rename(1, "owned").provide(app).run()).unwrap();
}

macro_rules! declare_nested {
    ($(#[$attribute:meta])* $inner:ident, $outer:ident) => {
        $(#[$attribute])*
        async fn $inner(log: &Log, suspend: bool, _argument: Guard) -> Result<Guard, Infallible> {
            let _local = log.guard("inner.local");
            if suspend {
                pending::<()>().await;
            }
            Ok(log.guard("output"))
        }

        $(#[$attribute])*
        async fn $outer(log: Log, suspend: bool, _argument: Guard) -> Result<(), Infallible> {
            let _local = log.guard("outer.local");
            let length = $inner(&log, false, log.guard("first")).await?.name.len();
            let _guard = log.guard(if length == 6 { "guard" } else { "unknown" });
            $inner(&log, suspend, log.guard("second")).await?;
            Ok(())
        }
    };
}

declare_nested!(native_inner, native_outer);
declare_nested!(
    #[effect]
    effect_inner,
    effect_outer
);

#[test]
fn nested_effects_drop_their_values_like_nested_async_fns() {
    let log = Log::default();

    let expected = observe(&log, |suspend| {
        let future = native_outer(log.clone(), suspend, log.guard("argument"));
        async { future.await.unwrap() }
    });
    let actual = observe(&log, |suspend| {
        let effect = effect_outer(log.clone(), suspend, log.guard("argument"));
        async { effect.run().await.unwrap() }
    });

    assert_eq!(expected.completed.len(), 9);
    assert_eq!(expected.dropped_suspended.len(), 5);
    assert_eq!(actual, expected);
}

macro_rules! declare_levels {
    ($name:ident calls $next:ident $($rest:ident)*) => {
        #[effect]
        #[requires(Store)]
        async fn $name(id: u64) -> Result<usize, StoreError> {
            let length = $next(id).await?;
            Ok(length + 1)
        }

        declare_levels!($next calls $($rest)*);
    };
    ($name:ident calls) => {
        #[effect]
        #[requires(Store)]
        async fn $name(id: u64) -> Result<usize, StoreError> {
            Ok(load(id).await?.len())
        }
    };
}

declare_levels!(first calls second third fourth fifth sixth seventh eighth ninth tenth eleventh);

#[test]
fn every_level_adds_the_same_amount_of_state() {
    macro_rules! sizes {
        ($($name:ident)*) => {
            [$(size_of_val(&$name(1).run_with(&App::default()))),*]
        };
    }

    let sizes = sizes!(ninth eighth seventh sixth fifth fourth third second first);
    let growth: Vec<_> = sizes.windows(2).map(|pair| pair[1] - pair[0]).collect();
    assert_eq!(growth, [growth[0]; 8]);

    let app = App::default();
    assert_eq!(block_on(first(1).run_with(&app)), Ok(6 + 10));
    assert_eq!(app.calls(), ["load 1"]);
}
