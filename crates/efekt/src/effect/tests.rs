use std::cell::{Cell, RefCell};
use std::future::poll_fn;
use std::string::String;
use std::task::Poll;
use std::vec::Vec;

use pollster::block_on;

use super::Effect;

#[derive(Debug, PartialEq)]
struct Failure(&'static str);

#[derive(Debug, PartialEq)]
struct Unique(u32);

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

fn step<R>(
    log: &RefCell<Vec<&'static str>>,
    start: &'static str,
    end: &'static str,
) -> Effect<impl AsyncFnOnce(&R) -> Result<&'static str, Failure>> {
    Effect::from_async(async move || {
        log.borrow_mut().push(start);
        yield_now().await;
        log.borrow_mut().push(end);
        Ok(end)
    })
}

#[test]
fn succeed_returns_its_value() {
    assert_eq!(block_on(Effect::succeed(42).run()), Ok::<_, Failure>(42),);
}

#[test]
fn fail_preserves_its_error() {
    assert_eq!(
        block_on(Effect::fail(Failure("invalid")).run()),
        Err::<u32, _>(Failure("invalid")),
    );
}

#[test]
fn from_fn_returns_either_outcome() {
    assert_eq!(
        block_on(Effect::from_fn(|| Ok::<_, Failure>(1)).run()),
        Ok(1)
    );
    assert_eq!(
        block_on(Effect::from_fn(|| Err::<u32, _>(Failure("sync"))).run()),
        Err(Failure("sync")),
    );
}

#[test]
fn from_async_resumes_after_suspending() {
    let program = Effect::from_async(async || {
        yield_now().await;
        Ok::<_, Failure>(1)
    });

    assert_eq!(block_on(program.run()), Ok(1));
}

#[test]
fn nothing_executes_before_the_future_is_polled() {
    let executions = Cell::new(0);
    let count = || executions.set(executions.get() + 1);

    let program = Effect::from_fn(|| {
        count();
        Ok::<_, Failure>(1)
    })
    .and_then(|value| {
        count();
        Effect::from_async(async move || {
            count();
            Ok(value + 1)
        })
    })
    .and_then(|value| {
        Effect::from_env(move |env: &u32| {
            count();
            let sum = value + *env;
            async move { Ok(sum) }
        })
    })
    .map(|value| {
        count();
        value * 2
    });
    assert_eq!(executions.get(), 0);

    let provided = program.provide(3);
    assert_eq!(executions.get(), 0);

    let future = provided.run();
    assert_eq!(executions.get(), 0);

    assert_eq!(block_on(future), Ok(10));
    assert_eq!(executions.get(), 5);
}

#[test]
fn an_eager_closure_does_not_execute_before_the_future_is_polled() {
    let executed = Cell::new(false);
    let program = Effect::from_env(|_: &()| {
        executed.set(true);
        async { Ok::<_, Failure>(()) }
    });

    let future = program.run();
    assert!(!executed.get());

    assert_eq!(block_on(future), Ok(()));
    assert!(executed.get());
}

#[test]
fn map_transforms_only_success() {
    assert_eq!(
        block_on(Effect::succeed(21).map(|value| value * 2).run()),
        Ok::<_, Failure>(42),
    );

    let called = Cell::new(false);
    let program = Effect::fail::<_, u32, _>(Failure("first")).map(|value| {
        called.set(true);
        value
    });
    assert_eq!(block_on(program.run()), Err(Failure("first")));
    assert!(!called.get());
}

#[test]
fn map_err_transforms_only_failure() {
    let program = Effect::fail::<_, u32, _>("low").map_err(Failure);
    assert_eq!(block_on(program.run()), Err(Failure("low")));

    let called = Cell::new(false);
    let program = Effect::succeed::<_, _, &str>(1).map_err(|error| {
        called.set(true);
        Failure(error)
    });
    assert_eq!(block_on(program.run()), Ok(1));
    assert!(!called.get());
}

#[test]
fn and_then_completes_the_first_effect_before_the_second() {
    let log = RefCell::default();
    let program = step(&log, "a starts", "a ends").and_then(|_| step(&log, "b starts", "b ends"));

    assert_eq!(block_on(program.run()), Ok("b ends"));
    assert_eq!(*log.borrow(), ["a starts", "a ends", "b starts", "b ends"]);
}

#[test]
fn and_then_short_circuits_on_failure() {
    let called = Cell::new(false);
    let program = Effect::fail::<_, u32, _>(Failure("first")).and_then(|value| {
        called.set(true);
        Effect::succeed(value)
    });

    assert_eq!(block_on(program.run()), Err(Failure("first")));
    assert!(!called.get());
}

#[test]
fn or_else_recovers_from_failure_with_another_error_type() {
    let program = Effect::fail("missing").or_else(|error| Effect::succeed(error.len()));
    assert_eq!(block_on(program.run()), Ok::<_, Failure>(7));

    let program =
        Effect::fail::<_, u32, _>("missing").or_else(|error| Effect::fail(Failure(error)));
    assert_eq!(block_on(program.run()), Err(Failure("missing")));
}

#[test]
fn or_else_is_skipped_on_success() {
    let called = Cell::new(false);
    let program = Effect::succeed::<_, _, Failure>(1).or_else(|error| {
        called.set(true);
        Effect::fail(error)
    });

    assert_eq!(block_on(program.run()), Ok(1));
    assert!(!called.get());
}

#[test]
fn zip_completes_the_first_effect_before_the_second() {
    let log = RefCell::default();
    let program = step(&log, "a starts", "a ends").zip(step(&log, "b starts", "b ends"));

    assert_eq!(block_on(program.run()), Ok(("a ends", "b ends")));
    assert_eq!(*log.borrow(), ["a starts", "a ends", "b starts", "b ends"]);
}

#[test]
fn zip_short_circuits_on_failure() {
    let log = RefCell::default();
    let program = Effect::fail::<_, u32, _>(Failure("first")).zip(step(&log, "b starts", "b ends"));

    assert_eq!(block_on(program.run()), Err(Failure("first")));
    assert!(log.borrow().is_empty());
}

#[test]
fn provided_effects_join_effects_with_other_environments() {
    let length = Effect::from_env(async |text: &String| Ok::<_, Failure>(text.len()));
    let doubled = Effect::from_env(async |number: &usize| Ok(*number * 2));

    let program = length.provide(String::from("efekt")).zip(doubled);

    assert_eq!(block_on(program.run_with(&4)), Ok((5, 8)));
}

#[test]
fn values_need_not_be_clone() {
    let program = Effect::succeed(Unique(1))
        .and_then(|unique| Effect::from_env(async move |env: &Unique| Ok((unique, env.0))))
        .map_err(|error: Failure| error);

    assert_eq!(
        block_on(program.provide(Unique(2)).run()),
        Ok((Unique(1), 2))
    );
}

#[test]
fn effects_and_their_outputs_can_borrow() {
    #[expect(
        clippy::needless_lifetimes,
        reason = "an elided output lifetime would be that of `&R`"
    )]
    fn first_word<'a, R>(
        text: &'a str,
    ) -> Effect<impl AsyncFnOnce(&R) -> Result<&'a str, Failure>> {
        Effect::from_fn(move || text.split(' ').next().ok_or(Failure("empty")))
    }

    let text = String::from("lazy effects");
    let word = block_on(first_word(&text).run()).unwrap();

    assert!(std::ptr::eq(word.as_ptr(), text.as_ptr()));
}

#[test]
fn run_with_leaves_the_environment_usable() {
    let log = RefCell::new(Vec::new());
    let record = |entry| {
        Effect::from_env(async move |log: &RefCell<Vec<u32>>| {
            log.borrow_mut().push(entry);
            Ok::<_, Failure>(())
        })
    };

    assert_eq!(block_on(record(1).run_with(&log)), Ok(()));
    assert_eq!(block_on(record(2).run_with(&log)), Ok(()));
    assert_eq!(log.into_inner(), [1, 2]);
}

#[test]
fn effects_run_other_effects_in_loops() {
    let program = Effect::from_env(async |limit: &u32| {
        let mut sum = 0;
        for value in 1..=*limit {
            sum += Effect::succeed::<_, _, Failure>(value)
                .run_with(limit)
                .await?;
        }
        Ok::<_, Failure>(sum)
    });

    assert_eq!(block_on(program.provide(4).run()), Ok(10));
}

#[test]
fn effects_can_move_to_another_thread() {
    let program = Effect::from_env(async |env: &Unique| Ok::<_, Failure>(env.0)).provide(Unique(1));

    let result = std::thread::spawn(move || block_on(program.run())).join();

    assert_eq!(result.unwrap(), Ok(1));
}

#[test]
fn an_effect_is_no_larger_than_its_captures() {
    let payload = [0_u8; 64];
    let program = Effect::from_env(async move |_: &()| Ok::<_, Failure>(payload));

    assert_eq!(size_of_val(&program), size_of_val(&payload));
    assert_eq!(
        size_of_val(&program.map(|bytes| bytes.len())),
        size_of_val(&payload)
    );
}
