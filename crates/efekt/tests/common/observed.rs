//! Observes what a program does for each outcome.

use std::ops::RangeInclusive;

use crate::script;

pub type Counts = (RangeInclusive<usize>, RangeInclusive<usize>);

/// Runs a program with every script. Returns the reads and writes of the executions that succeed, and
/// of those that fail.
macro_rules! observe_outcomes {
    ($program:expr) => {{
        let app = $crate::script::App::default();
        let mut executions = [Vec::new(), Vec::new()];
        loop {
            let failed = pollster::block_on($program.run_with(&app)).is_err();
            let counts = (app.store.reads.get(), app.store.writes.get());
            executions[usize::from(failed)].push(counts);
            assert!(executions[0].len() + executions[1].len() < 10_000);
            if !app.store.advance() {
                break executions.map(|executions| $crate::observed::ranges(&executions));
            }
        }
    }};
}

pub fn ranges(executions: &[(usize, usize)]) -> Option<Counts> {
    let (reads, writes): (Vec<_>, Vec<_>) = executions.iter().copied().unzip();
    (!reads.is_empty()).then(|| (script::range(&reads), script::range(&writes)))
}

pub(crate) use observe_outcomes;
