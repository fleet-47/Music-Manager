//! The pipeline (F11): the runner the screen talks to, the one stage loop, sources sync, intake,
//! sync out and the tools check.

mod failure;
mod intake;
pub mod outside;
mod queues;
mod runner;
mod scan;
mod sources_sync;
mod stage;
mod sync_out;
mod tools;

#[cfg(test)]
mod tests;

use std::time::{SystemTime, UNIX_EPOCH};

pub use queues::Enrich;
pub use runner::{DownloadJob, Jobs, LiveError, Parts, Runner, Tuning};
pub use scan::{ReadTags, read_tags};

/// Seconds since the Unix epoch; 0 if the clock is before it.
#[must_use]
pub(crate) fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}
