#![allow(warnings)]

use std::cell::{Cell, RefCell};
use std::future::Future;
use std::ops::*;
use std::pin::pin;
use std::task::{Context, Poll, Waker};

use efekt::{Computation, Effect, Environment, effect, grade, service};

pub struct Read;
pub struct Write;
pub struct Network;
pub struct Email;

#[service]
pub trait Store {
    #[emits(Read)]
    async fn read(&self) -> Result<i64, i64>;
    #[emits(Write)]
    async fn write(&self) -> Result<i64, i64>;
    #[emits(Read = 2, Write)]
    async fn synchronize(&self) -> Result<i64, i64>;
    #[emits(Read = at_most(1))]
    async fn cached(&self) -> Result<i64, i64>;
    #[emits()]
    async fn flush(&self) -> Result<i64, i64>;
}

#[service]
pub trait Remote {
    #[emits(Network)]
    async fn fetch(&self) -> Result<i64, i64>;
    #[emits(Email)]
    async fn send(&self) -> Result<i64, i64>;
}

#[service]
pub trait Oracle {
    #[emits()]
    fn decide(&self) -> bool;
}

#[derive(Default)]
pub struct Script {
    decisions: RefCell<Vec<bool>>,
    position: Cell<usize>,
    trace: RefCell<Vec<u8>>,
    suspensions: RefCell<Vec<usize>>,
}

impl Script {
    fn next(&self) -> bool {
        let position = self.position.replace(self.position.get() + 1);
        self.decisions.borrow().get(position).copied().unwrap_or(false)
    }

    async fn perform(&self, labels: &[u8], can_fail: bool) -> Result<i64, i64> {
        self.trace.borrow_mut().extend(labels);
        let mut is_ready = false;
        std::future::poll_fn(|_| if std::mem::replace(&mut is_ready, true) { Poll::Ready(()) } else { Poll::Pending }).await;
        let progress = self.trace.borrow().len() as i64;
        if can_fail && self.next() { Err(progress) } else { Ok(progress) }
    }

    fn advance(&self, limit: usize) -> bool {
        let mut decisions = self.decisions.borrow_mut();
        let used = self.position.take().min(limit);
        decisions.truncate(used);
        decisions.resize(used, false);
        while decisions.pop_if(|decision| *decision).is_some() {}
        self.trace.take();
        self.suspensions.take();
        decisions.last_mut().map(|last| *last = true).is_some()
    }
}

#[derive(Default, Environment)]
pub struct World {
    #[provides(Store)]
    #[provides(Remote)]
    #[provides(Oracle)]
    script: Script,
}

impl Store for Script {
    async fn read(&self) -> Result<i64, i64> { self.perform(&[0], true).await }
    async fn write(&self) -> Result<i64, i64> { self.perform(&[1], true).await }
    async fn synchronize(&self) -> Result<i64, i64> { self.perform(&[0, 0, 1], true).await }
    async fn cached(&self) -> Result<i64, i64> {
        if self.next() { self.perform(&[0], false).await } else { self.perform(&[], false).await }
    }
    async fn flush(&self) -> Result<i64, i64> { self.perform(&[], false).await }
}

impl Remote for Script {
    async fn fetch(&self) -> Result<i64, i64> { self.perform(&[2], true).await }
    async fn send(&self) -> Result<i64, i64> { self.perform(&[3], false).await }
}

impl Oracle for Script {
    fn decide(&self) -> bool { self.next() }
}

pub fn n(value: i64) -> i64 { value }
pub fn at(index: i64) -> usize { usize::from(index % 2 != 0) }
pub fn amount(value: i64) -> i64 { value.rem_euclid(3) + 1 }
pub fn positive(value: i64) -> Option<i64> { (value > 0).then_some(value) }
pub fn pair(left: i64, right: i64) -> i64 { left * 2 + right }
pub fn tuple((left, right): (i64, i64)) -> i64 { left * 2 + right }
pub fn array([left, right]: [i64; 2]) -> i64 { left * 2 + right }
pub fn range(Range { start, end }: Range<i64>) -> i64 { start * 2 + end }
pub fn table(value: i64) -> [i64; 2] { [value * 2, value * 2 + 1] }

pub type Numbers = Result<i64, i64>;
pub use core::result::Result::{Err as Bad, Ok as Good};
pub mod swapped { pub use core::result::Result::{Err as Ok, Ok as Err}; }
pub fn success(value: i64) -> Result<i64, i64> { Ok(value) }
pub fn failure(error: i64) -> Result<i64, i64> { Err(error) }
pub fn same(result: Result<i64, i64>) -> Result<i64, i64> { result }
pub fn flip(result: Result<i64, i64>) -> Result<i64, i64> { match result { Ok(value) => Err(value), Err(error) => Ok(error) } }

pub trait Hijack { fn map(self, change: impl FnOnce(i64) -> i64) -> Result<i64, i64>; }
impl Hijack for &Result<i64, i64> { fn map(self, _: impl FnOnce(i64) -> i64) -> Result<i64, i64> { flip(*self) } }

pub const END: i64 = 1;
pub const one: i64 = 1;

pub mod limits {
    pub const P0: i64 = 0;
    pub const P1: i64 = P0 + 1;
    pub const P2: i64 = P1 + 1;
    pub const P3: i64 = P2 + 1;
    pub const P4: i64 = P3 + 1;
    pub const P5: i64 = P4 + 1;
    pub const P6: i64 = P5 + 1;
    pub const P7: i64 = P6 + 1;
    pub const P8: i64 = P7 + 1;
}

pub struct Number(pub i64);

impl Number {
    pub fn pair(self, right: i64) -> i64 { self.0 * 2 + right }
}

pub struct Both { pub right: i64, pub left: i64 }

impl Both {
    pub fn pair(self) -> i64 { self.left * 2 + self.right }
}

pub struct Grid(pub [i64; 2]);

impl Index<i64> for Grid {
    type Output = i64;
    fn index(&self, index: i64) -> &i64 { &self.0[at(index)] }
}

impl IndexMut<i64> for Grid {
    fn index_mut(&mut self, index: i64) -> &mut i64 { &mut self.0[at(index)] }
}

pub struct Overloaded(pub i64);

macro_rules! overload {
    ($($name:ident $method:ident $operator:tt)*) => {
        $(impl $name<i64> for Overloaded {
            fn $method(&mut self, value: i64) { self.0 $operator value; }
        })*
    };
}

overload! {
    AddAssign add_assign +=
    SubAssign sub_assign -=
    MulAssign mul_assign *=
    DivAssign div_assign /=
    RemAssign rem_assign %=
    BitXorAssign bitxor_assign ^=
    BitAndAssign bitand_assign &=
    BitOrAssign bitor_assign |=
    ShlAssign shl_assign <<=
    ShrAssign shr_assign >>=
}

pub fn block_on<F: Future>(world: &World, future: F) -> F::Output {
    let mut future = pin!(future);
    let mut context = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(output) = future.as_mut().poll(&mut context) { return output; }
        let length = world.script.trace.borrow().len();
        world.script.suspensions.borrow_mut().push(length);
    }
}

pub fn explore(name: &str, executions: usize, decisions: usize, run: impl Fn(&World) -> Result<i64, i64>) {
    use std::fmt::Write as _;
    let world = World::default();
    let mut text = String::new();
    for _ in 0..executions {
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(&world)));
        text.push_str(name);
        let _ = match outcome {
            Ok(Ok(value)) => write!(text, " ok {value} "),
            Ok(Err(error)) => write!(text, " err {error} "),
            Err(_) => write!(text, " panic "),
        };
        for label in &*world.script.trace.borrow() { let _ = write!(text, "{label}"); }
        for length in &*world.script.suspensions.borrow() { let _ = write!(text, " {length}"); }
        text.push('\n');
        if !world.script.advance(decisions) { break; }
    }
    print!("{text}");
}
