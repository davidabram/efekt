//! Records when values are dropped.

use std::pin::pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Waker};

use pollster::block_on;

#[derive(Clone, Default)]
pub struct Log(Arc<Mutex<Vec<&'static str>>>);

impl Log {
    pub fn guard(&self, name: &'static str) -> Guard {
        Guard {
            name,
            log: self.clone(),
        }
    }

    pub fn take(&self) -> Vec<&'static str> {
        std::mem::take(&mut self.0.lock().unwrap())
    }
}

/// Records its name when it is dropped.
pub struct Guard {
    pub name: &'static str,
    pub log: Log,
}

impl Drop for Guard {
    fn drop(&mut self) {
        self.log.0.lock().unwrap().push(self.name);
    }
}

/// What was dropped at each stage in the life of a future.
#[derive(Debug, PartialEq)]
pub struct Drops {
    pub constructed: Vec<&'static str>,
    pub dropped_unpolled: Vec<&'static str>,
    pub completed: Vec<&'static str>,
    pub suspended: Vec<&'static str>,
    pub dropped_suspended: Vec<&'static str>,
}

/// Observes the futures of a method whose argument decides whether it suspends forever.
pub fn observe<F: Future<Output = ()>>(log: &Log, call: impl Fn(bool) -> F) -> Drops {
    let future = call(false);
    let constructed = log.take();
    drop(future);
    let dropped_unpolled = log.take();

    block_on(call(false));
    let completed = log.take();

    let suspended = {
        let mut future = pin!(call(true));
        let mut context = Context::from_waker(Waker::noop());
        assert!(future.as_mut().poll(&mut context).is_pending());
        log.take()
    };
    let dropped_suspended = log.take();

    Drops {
        constructed,
        dropped_unpolled,
        completed,
        suspended,
        dropped_suspended,
    }
}
