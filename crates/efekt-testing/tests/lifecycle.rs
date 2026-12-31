//! Creates, polls and drops effects in any order, and compares them with a model.

use std::cell::{Cell, RefCell};
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

use efekt::{Effect, Environment, effect, service};
use efekt_testing::profile::{Profile, settings};
use hegel::{Hegel, TestCase, generators as gs};

/// Something that an effect does.
struct Performs;

/// An effect, as a tree of combinators.
#[derive(Clone, Debug)]
enum Plan {
    /// Performs a step that waits a number of times, and then succeeds or fails.
    Step(u8, Result<u8, u8>),
    /// Performs a step within a synchronous closure.
    Closure(Result<u8, u8>),
    /// Succeeds or fails at once.
    Done(Result<u8, u8>),
    /// Runs a part within an effectful function.
    Function(Box<Self>),
    Map(Box<Self>),
    MapErr(Box<Self>),
    AndThen(Box<Self>, Box<Self>),
    OrElse(Box<Self>, Box<Self>),
    Zip(Box<Self>, Box<Self>),
    /// Performs three steps, or fewer if one of them fails.
    Batch(u8, [Result<u8, u8>; 3]),
    /// Performs up to three steps, until one of them succeeds.
    Retry(u8, [Result<u8, u8>; 3]),
}

/// What an effect did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Event {
    /// A step starts.
    Start,
    /// A step completes.
    End,
}

#[service]
trait Steps {
    #[emits(Performs)]
    async fn step(&self, waits: u8, result: Result<u8, u8>) -> Result<u8, u8>;
}

#[derive(Default)]
struct Recorder {
    events: RefCell<Vec<Event>>,
    /// The number of steps that started and still exist.
    running: Cell<usize>,
}

struct Running<'a>(&'a Cell<usize>);

impl Drop for Running<'_> {
    fn drop(&mut self) {
        self.0.set(self.0.get() - 1);
    }
}

impl Steps for Recorder {
    async fn step(&self, waits: u8, result: Result<u8, u8>) -> Result<u8, u8> {
        self.events.borrow_mut().push(Event::Start);
        self.running.set(self.running.get() + 1);
        let _running = Running(&self.running);
        let mut remaining = waits;
        std::future::poll_fn(|_| {
            if remaining == 0 {
                return Poll::Ready(());
            }
            remaining -= 1;
            Poll::Pending
        })
        .await;
        self.events.borrow_mut().push(Event::End);
        result
    }
}

#[derive(Default, Environment)]
struct World {
    #[provides(Steps)]
    recorder: Recorder,
}

type Execution = Pin<Box<dyn Future<Output = Result<u8, u8>>>>;

#[effect]
#[requires(Steps)]
#[effects(Performs = exactly(1))]
async fn step(waits: u8, result: Result<u8, u8>) -> Result<u8, u8> {
    env.steps().step(waits, result).await
}

/// Whether an error can happen before the last step depends on the outcome.
#[effect]
#[requires(Steps)]
#[effects(on_ok(Performs = exactly(3)), on_err(Performs = between(1, 3)))]
async fn batch(waits: u8, results: [Result<u8, u8>; 3]) -> Result<u8, u8> {
    let mut sum = 0;
    for index in 0..3 {
        sum += step(waits, results[index]).await?;
    }
    Ok(sum)
}

#[effect]
#[requires(Steps)]
#[effects(on_ok(Performs = between(1, 3)), on_err(Performs = exactly(3)))]
async fn retry(waits: u8, results: [Result<u8, u8>; 3]) -> Result<u8, u8> {
    for index in 0..2 {
        if let Ok(value) = step(waits, results[index]).await {
            return Ok(value);
        }
    }
    step(waits, results[2]).await
}

/// Prepares an effect, and starts to drive it. This must not do anything yet.
fn prepare(plan: Plan, world: Rc<World>) -> Execution {
    let part = |plan: Box<Plan>| {
        Effect::from_env(async move |world: &Rc<World>| prepare(*plan, world.clone()).await)
    };
    match plan {
        Plan::Step(waits, result) => {
            Box::pin(async move { step(waits, result).run_with(&*world).await })
        }
        Plan::Batch(waits, results) => {
            Box::pin(async move { batch(waits, results).run_with(&*world).await })
        }
        Plan::Retry(waits, results) => {
            Box::pin(async move { retry(waits, results).run_with(&*world).await })
        }
        Plan::Closure(result) => {
            let recorder = world.clone();
            let record = move || {
                recorder
                    .recorder
                    .events
                    .borrow_mut()
                    .extend([Event::Start, Event::End]);
                result
            };
            Box::pin(Effect::from_fn(record).run_with(world))
        }
        Plan::Done(Ok(value)) => Box::pin(Effect::succeed(value).run_with(world)),
        Plan::Done(Err(error)) => Box::pin(Effect::fail(error).run_with(world)),
        Plan::Function(plan) => Box::pin(async move { part(plan).run_with(world).await }),
        Plan::Map(plan) => Box::pin(part(plan).map(|value| value + 1).run_with(world)),
        Plan::MapErr(plan) => Box::pin(part(plan).map_err(|error| error + 1).run_with(world)),
        Plan::AndThen(first, second) => {
            let second = move |value| part(second).map(move |other: u8| other.wrapping_add(value));
            Box::pin(part(first).and_then(second).run_with(world))
        }
        Plan::OrElse(first, second) => {
            let second = move |error| part(second).map(move |other: u8| other.wrapping_add(error));
            Box::pin(part(first).or_else(second).run_with(world))
        }
        Plan::Zip(first, second) => {
            let zip = part(first).zip(part(second));
            Box::pin(
                zip.map(|(left, right)| left.wrapping_mul(3).wrapping_add(right))
                    .run_with(world),
            )
        }
    }
}

impl Plan {
    fn draw(tc: &TestCase, depth: u8) -> Self {
        let number =
            |greatest: u8| tc.draw_silent(gs::integers::<u8>().min_value(0).max_value(greatest));
        let result = || {
            if number(2) == 2 {
                Err(number(3))
            } else {
                Ok(number(3))
            }
        };
        let part = || Box::new(Self::draw(tc, depth - 1));
        let results = || [result(), result(), result()];
        match number(if depth == 0 { 5 } else { 13 }) {
            0 | 1 => Self::Step(number(2), result()),
            2 => Self::Closure(result()),
            3 => Self::Done(result()),
            4 => Self::Batch(number(2), results()),
            5 => Self::Retry(number(2), results()),
            6 => Self::Function(part()),
            7 => Self::Map(part()),
            8 => Self::MapErr(part()),
            9 | 10 => Self::AndThen(part(), part()),
            11 | 12 => Self::OrElse(part(), part()),
            _ => Self::Zip(part(), part()),
        }
    }

    /// Appends what each poll does, and returns the result.
    ///
    /// The last list belongs to the poll that has not ended yet.
    fn follow(&self, polls: &mut Vec<Vec<Event>>) -> Result<u8, u8> {
        let add = |polls: &mut Vec<Vec<Event>>, event| {
            if let Some(events) = polls.last_mut() {
                events.push(event);
            }
        };
        let step = |polls: &mut Vec<Vec<Event>>, waits: u8, result| {
            add(polls, Event::Start);
            polls.extend((0..waits).map(|_| Vec::new()));
            add(polls, Event::End);
            result
        };
        match self {
            Self::Step(waits, result) => step(polls, *waits, *result),
            Self::Batch(waits, results) => {
                let results = results.iter();
                results.map(|result| step(polls, *waits, *result)).sum()
            }
            Self::Retry(waits, [first, second, third]) => {
                let result = step(polls, *waits, *first);
                let result = result.or_else(|_| step(polls, *waits, *second));
                result.or_else(|_| step(polls, *waits, *third))
            }
            Self::Closure(result) => {
                add(polls, Event::Start);
                add(polls, Event::End);
                *result
            }
            Self::Done(result) => *result,
            Self::Function(plan) => plan.follow(polls),
            Self::Map(plan) => plan.follow(polls).map(|value| value + 1),
            Self::MapErr(plan) => plan.follow(polls).map_err(|error| error + 1),
            Self::AndThen(first, second) => {
                let value = first.follow(polls)?;
                second.follow(polls).map(|other| other.wrapping_add(value))
            }
            Self::OrElse(first, second) => match first.follow(polls) {
                Ok(value) => Ok(value),
                Err(error) => second.follow(polls).map(|other| other.wrapping_add(error)),
            },
            Self::Zip(first, second) => {
                let left = first.follow(polls)?;
                let right = second.follow(polls)?;
                Ok(left.wrapping_mul(3).wrapping_add(right))
            }
        }
    }
}

/// An effect that has been created.
struct Started {
    /// Nothing if it has completed or has been dropped.
    execution: Option<Execution>,
    world: Rc<World>,
    /// What each poll should do.
    polls: Vec<Vec<Event>>,
    result: Result<u8, u8>,
    /// How often it has been polled.
    count: usize,
}

impl Started {
    fn expected(&self) -> Vec<Event> {
        self.polls[..self.count].concat()
    }
}

#[derive(Default)]
struct Machine {
    effects: Vec<Started>,
}

impl Machine {
    fn choose(&mut self, tc: &TestCase) -> &mut Started {
        tc.assume(!self.effects.is_empty());
        let last = self.effects.len() - 1;
        let index = tc.draw(gs::integers::<usize>().min_value(0).max_value(last));
        &mut self.effects[index]
    }
}

#[expect(
    clippy::needless_pass_by_value,
    reason = "Hegel calls the rules with a value"
)]
#[hegel::state_machine]
impl Machine {
    #[rule]
    fn create(&mut self, tc: TestCase) {
        let plan = Plan::draw(&tc, 3);
        tc.note(&format!("{plan:?}"));
        let mut polls = vec![Vec::new()];
        let result = plan.follow(&mut polls);
        let world = Rc::new(World::default());
        self.effects.push(Started {
            execution: Some(prepare(plan, world.clone())),
            world,
            polls,
            result,
            count: 0,
        });
    }

    #[rule(weight = 6)]
    fn poll(&mut self, tc: TestCase) {
        let started = self.choose(&tc);
        let Some(execution) = &mut started.execution else {
            return;
        };
        let mut context = Context::from_waker(Waker::noop());
        let poll = execution.as_mut().poll(&mut context);
        started.count += 1;
        if started.count == started.polls.len() {
            assert_eq!(poll, Poll::Ready(started.result));
            started.execution = None;
        } else {
            assert_eq!(poll, Poll::Pending);
        }
    }

    #[rule]
    fn cancel(&mut self, tc: TestCase) {
        self.choose(&tc).execution = None;
    }

    #[invariant(always_run)]
    fn only_polls_have_effects(&self, _: TestCase) {
        for started in &self.effects {
            assert_eq!(*started.world.recorder.events.borrow(), started.expected());
        }
    }

    #[invariant(always_run)]
    fn no_step_survives_its_effect(&self, _: TestCase) {
        for started in &self.effects {
            let events = started.expected();
            let is_within_step = events.last() == Some(&Event::Start);
            let running = usize::from(is_within_step && started.execution.is_some());
            assert_eq!(started.world.recorder.running.get(), running);
        }
    }

    #[invariant(always_run)]
    fn an_effect_owns_its_environment_until_it_ends(&self, _: TestCase) {
        for started in &self.effects {
            let owners = Rc::strong_count(&started.world);
            assert_eq!(owners > 1, started.execution.is_some());
        }
    }
}

#[test]
fn effects_act_only_while_they_are_polled() {
    let steps = Profile::current().choose(30, 60, 100);
    Hegel::new(move |tc| {
        hegel::stateful::machine(Machine::default())
            .steps(steps)
            .run(tc);
    })
    .settings(settings(500, 5_000, 50_000))
    .run();
}
