//! The popups the app can have open, as data. The view draws them; [`super::App`] opens, feeds
//! and closes them. At most one is on top; the others wait under it.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use sdl_core::{Device, ReviewChoice, SongId};
use sdl_form::Input;

/// The Sources form: its input, and whether the state has shown the form yet.
#[derive(Debug, Default)]
pub struct SourcesPopup {
    /// Opened by `u` to sync the sources ticked before: once signed in with the lists there, it
    /// starts the sync and closes without being filled in. Asking for the browser makes it an
    /// ordinary form.
    pub quick: bool,
    /// What was typed and ticked.
    pub input: Input,
    /// Whether the state has held the form since it was opened; once it has, the form closing in
    /// the state closes the popup.
    pub seen: bool,
    /// Whether the ticks have been set from the state yet.
    pub prepared: bool,
}

/// The Destinations form: its input, whether the state has held the form yet, and whether what is
/// on show has been sent once.
#[derive(Debug, Default)]
pub struct DestinationsPopup {
    /// What was typed and chosen.
    pub input: Input,
    /// Whether the state has held the form since it was opened.
    pub seen: bool,
    /// Whether what is on show has been sent since the form arrived.
    pub shown: bool,
}

/// The question "Eject <device>?" (F10).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EjectPopup {
    /// The player to eject.
    pub device: Device,
    /// Whether the Eject button has the focus; the question starts on the answer that does no
    /// damage.
    pub yes: bool,
    /// Whether the state offered the eject (it goes when the offer goes), rather than `e`.
    pub offered: bool,
    /// When the countdown started: while the question is on top; `None` while it waits under
    /// another popup, and it starts again from the full time when it is back on top.
    pub since: Option<Instant>,
}

/// How long the eject question waits before it ejects by itself (F10).
pub const EJECT_COUNTDOWN: Duration = Duration::from_secs(30);

impl EjectPopup {
    /// A question about `device`, with the focus on "Keep mounted".
    #[must_use]
    pub const fn new(device: Device, offered: bool) -> Self {
        Self {
            device,
            yes: false,
            offered,
            since: None,
        }
    }

    /// How long until the countdown's number changes.
    #[must_use]
    pub fn until_next_second(&self, now: Instant) -> Duration {
        let spent = self
            .since
            .map_or(Duration::ZERO, |since| now.saturating_duration_since(since));
        let left = EJECT_COUNTDOWN.saturating_sub(spent);
        match left.subsec_nanos() {
            0 if left.is_zero() => Duration::ZERO,
            0 => Duration::from_secs(1),
            nanos => Duration::new(0, nanos),
        }
    }

    /// Whole seconds the countdown has left at `now`, rounded up.
    #[must_use]
    pub fn seconds_left(&self, now: Instant) -> u64 {
        let spent = self
            .since
            .map_or(Duration::ZERO, |since| now.saturating_duration_since(since));
        let left = EJECT_COUNTDOWN.saturating_sub(spent);
        left.as_secs()
            .saturating_add(u64::from(left.subsec_nanos() > 0))
    }
}

/// The detail of one held song in Review: which song, and what was chosen for it so far.
#[derive(Debug)]
pub struct ReviewDetail {
    /// The song shown.
    pub song: SongId,
    /// What was chosen and typed.
    pub input: Input,
}

/// Review (F8): the list of held songs, one song's detail while it is shown, and the choices made.
#[derive(Debug, Default)]
pub struct ReviewPopup {
    /// The list's filter, highlight and so on.
    pub list: Input,
    /// The song whose detail is shown, if one is.
    pub detail: Option<ReviewDetail>,
    /// The choice made so far for each song.
    pub chosen: BTreeMap<SongId, ReviewChoice>,
    /// Whether the state has held Review's songs since it was opened.
    pub seen: bool,
}

/// One open popup. The last one in [`super::App::popups`] is on top.
#[derive(Debug)]
pub enum Popup {
    /// Every key, mouse action and glyph; `scroll` is the first line shown.
    Help {
        /// First line shown.
        scroll: usize,
    },
    /// The Sources form (F4).
    Sources(SourcesPopup),
    /// The paste box (F5): its input.
    Paste(Input),
    /// Review (F8).
    Review(ReviewPopup),
    /// The library chooser (F12): its input.
    Library(Input),
    /// The Destinations form (F10).
    Destinations(DestinationsPopup),
    /// The attention list (F1); `scroll` is the first line shown, `at` the song the keyboard is
    /// on.
    Attention {
        /// First line shown.
        scroll: usize,
        /// The song the keyboard is on.
        at: usize,
    },
    /// The eject question (F10).
    Eject(EjectPopup),
    /// The question Esc asks in Review with choices made: apply them, or discard them; whether
    /// its Apply button has the focus. Review waits under it.
    ApplyChoices {
        /// Whether Apply has the focus; the question starts on it, which loses nothing.
        yes: bool,
    },
    /// The question before quitting while something runs; whether its Quit button has the
    /// focus.
    Quit {
        /// Whether Quit has the focus; the question starts on the answer that does no damage.
        yes: bool,
    },
}
