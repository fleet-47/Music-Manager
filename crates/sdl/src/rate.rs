//! The rate and the time left (F1), worked out from the state's finished counts: songs finished
//! in the last five minutes give songs a minute, songs still to do at that pace give the time
//! left, and the graph is songs finished per minute. Nothing is shown before a song has
//! finished.

use std::fmt::Write as _;
use std::time::Duration;

use sdl_core::Finished;

/// Minutes the rate looks back (F1).
const WINDOW_MINUTES: u64 = 5;

/// Songs a minute, rounded to the nearest: the songs finished in the last five minutes over
/// five; `None` when none finished in them. Fewer than five in five minutes is under one a
/// minute, which is zero here.
#[must_use]
pub fn per_minute(finished: &Finished) -> Option<u64> {
    let recent = finished.in_last_five_minutes();
    (recent > 0).then(|| {
        if recent < WINDOW_MINUTES {
            0
        } else {
            recent
                .saturating_add(WINDOW_MINUTES / 2)
                .checked_div(WINDOW_MINUTES)
                .unwrap_or(0)
        }
    })
}

/// How long `to_do` songs take at the present pace; `None` with nothing to do or no rate.
#[must_use]
pub fn time_left(finished: &Finished, to_do: u64) -> Option<Duration> {
    let recent = finished.in_last_five_minutes();
    (recent > 0 && to_do > 0).then(|| {
        Duration::from_secs(
            to_do
                .saturating_mul(WINDOW_MINUTES.saturating_mul(60))
                .checked_div(recent)
                .unwrap_or(0),
        )
    })
}

/// Songs finished in each of the last minutes the state carries, oldest first, the latest
/// minute last; empty when there is no rate.
#[must_use]
pub fn graph(finished: &Finished) -> Vec<u64> {
    if per_minute(finished).is_none() {
        return Vec::new();
    }
    finished
        .per_minute
        .iter()
        .map(|count| u64::from(*count))
        .collect()
}

/// The rate as the card writes it: `17/min`, or `<1/min` below one a minute.
#[must_use]
pub fn rate_words(per_minute: u64) -> String {
    if per_minute == 0 {
        "<1/min".to_owned()
    } else {
        format!("{per_minute}/min")
    }
}

/// The time left as the card writes it: `◷ 3 m`, `◷ 1 h 5 m`.
#[must_use]
pub fn left_words(left: Duration) -> String {
    let minutes = left.as_secs().div_ceil(60);
    let mut text = "◷ ".to_owned();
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
    text
}

/// The rate and time left as the card writes them: `17/min ◷ 3 m`.
#[must_use]
pub fn words(per_minute: u64, left: Option<Duration>) -> String {
    let mut text = rate_words(per_minute);
    if let Some(left) = left {
        text.push(' ');
        text.push_str(&left_words(left));
    }
    text
}
