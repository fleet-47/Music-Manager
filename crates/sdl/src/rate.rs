//! The rate and the time left (F1), worked out from the states the screen receives: songs
//! finished in the last five minutes give songs a minute, songs still to do divided by that give
//! the time left, and the graph is songs finished per minute. Nothing is shown before a song has
//! finished.

use std::collections::VecDeque;
use std::fmt::Write as _;
use std::time::{Duration, Instant};

/// How far back the rate looks.
const WINDOW: Duration = Duration::from_mins(5);

/// How far back the graph looks, and so how long a finished song is remembered.
const KEEP: Duration = Duration::from_mins(30);

/// Songs finished, as the states received show them.
#[derive(Debug, Clone, Default)]
pub struct Rate {
    /// The finished count the last state had.
    last: Option<u64>,
    /// When songs finished and how many, oldest first.
    events: VecDeque<(Instant, u64)>,
}

impl Rate {
    /// A state arrived at `now` saying `finished` songs are done. The first state, and a count
    /// that went down (another library was chosen), only set the baseline.
    pub fn observe(&mut self, now: Instant, finished: u64) {
        if let Some(before) = self.last
            && finished > before
        {
            self.events
                .push_back((now, finished.saturating_sub(before)));
        }
        self.last = Some(finished);
        while self
            .events
            .front()
            .is_some_and(|(at, _)| now.saturating_duration_since(*at) > KEEP)
        {
            self.events.pop_front();
        }
    }

    /// Forget everything: what is counted is now something else (another library or line).
    pub fn reset(&mut self) {
        self.last = None;
        self.events.clear();
    }

    /// Songs finished in the last five minutes.
    fn recent(&self, now: Instant) -> u64 {
        self.events
            .iter()
            .filter(|(at, _)| now.saturating_duration_since(*at) <= WINDOW)
            .fold(0_u64, |sum, (_, songs)| sum.saturating_add(*songs))
    }

    /// Songs a minute, once a song has finished in the last five minutes.
    #[must_use]
    pub fn per_minute(&self, now: Instant) -> Option<u64> {
        let finished = self.recent(now);
        (finished > 0).then(|| finished.div_ceil(WINDOW.as_secs().saturating_div(60)))
    }

    /// How long `to_do` songs take at the present rate; `None` with nothing to do or no rate.
    #[must_use]
    pub fn time_left(&self, now: Instant, to_do: u64) -> Option<Duration> {
        let rate = self.per_minute(now)?;
        (to_do > 0)
            .then(|| Duration::from_secs(to_do.saturating_mul(60).checked_div(rate).unwrap_or(0)))
    }

    /// Songs finished in each of the last `minutes` minutes, oldest first; empty before a song
    /// has finished in the last five minutes.
    #[must_use]
    pub fn graph(&self, now: Instant, minutes: usize) -> Vec<u64> {
        if self.per_minute(now).is_none() {
            return Vec::new();
        }
        let mut buckets = vec![0_u64; minutes];
        for (at, songs) in &self.events {
            let age = now
                .saturating_duration_since(*at)
                .as_secs()
                .saturating_div(60);
            let from_end = usize::try_from(age).unwrap_or(usize::MAX);
            if from_end < minutes
                && let Some(slot) =
                    buckets.get_mut(minutes.saturating_sub(1).saturating_sub(from_end))
            {
                *slot = slot.saturating_add(*songs);
            }
        }
        buckets
    }
}

/// The rate and time left as the card writes them: `17/min ◷ 3 m`.
#[must_use]
pub fn words(per_minute: u64, left: Option<Duration>) -> String {
    let mut text = format!("{per_minute}/min");
    if let Some(left) = left {
        let minutes = left.as_secs().div_ceil(60);
        text.push_str(" ◷ ");
        let _ = if minutes >= 60 {
            write!(
                text,
                "{} h {} m",
                minutes.saturating_div(60),
                minutes.checked_rem(60).unwrap_or(0)
            )
        } else {
            write!(text, "{minutes} m")
        };
    }
    text
}
