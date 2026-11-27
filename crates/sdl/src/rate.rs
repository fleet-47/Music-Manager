//! The rate and the time left (F1), worked out from the state's finished counts: songs finished
//! in the last five minutes give songs a minute, songs still to do divided by that give the time
//! left, and the graph is songs finished per minute. Nothing is shown before a song has
//! finished.

use std::fmt::Write as _;
use std::time::Duration;

use sdl_core::Finished;

/// Minutes the rate looks back (F1).
const WINDOW_MINUTES: u64 = 5;

/// Songs a minute: the songs finished in the last five minutes over five; `None` when none
/// finished in them.
#[must_use]
pub fn per_minute(finished: &Finished) -> Option<u64> {
    let recent = finished.in_last_five_minutes();
    (recent > 0).then(|| recent.div_ceil(WINDOW_MINUTES))
}

/// How long `to_do` songs take at the present rate; `None` with nothing to do or no rate.
#[must_use]
pub fn time_left(finished: &Finished, to_do: u64) -> Option<Duration> {
    let rate = per_minute(finished)?;
    (to_do > 0)
        .then(|| Duration::from_secs(to_do.saturating_mul(60).checked_div(rate).unwrap_or(0)))
}

/// Songs finished in each of the last `minutes` minutes, oldest first, the latest minute last;
/// empty when there is no rate.
#[must_use]
pub fn graph(finished: &Finished, minutes: usize) -> Vec<u64> {
    if per_minute(finished).is_none() {
        return Vec::new();
    }
    let counts: Vec<u64> = finished
        .per_minute
        .iter()
        .map(|count| u64::from(*count))
        .collect();
    let kept = counts.len().saturating_sub(minutes);
    let mut graph = vec![0_u64; minutes.saturating_sub(counts.len())];
    graph.extend(counts.iter().skip(kept));
    graph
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
