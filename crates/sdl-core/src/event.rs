//! The events that tasks send to the UI.

use std::time::Duration;

use crate::Device;

/// Id of the Liked Songs entry in a list of [`ListChoice`]. It contains a hyphen, which a Spotify
/// playlist id (base 62) never does, so it cannot collide with one.
pub const LIKED_SONGS_ID: &str = "liked-songs";

/// Name of the Liked Songs list, and so of its playlist file (`Liked Songs.m3u8`).
pub const LIKED_SONGS_NAME: &str = "Liked Songs";

/// A Spotify list offered for ticking.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListChoice {
    /// List name (`Liked Songs` or the playlist name).
    pub name: String,
    /// List id: [`LIKED_SONGS_ID`] or the Spotify playlist id.
    pub id: String,
    /// Number of songs in the list.
    pub count: usize,
}

/// Spotify sign-in progress. A sign-in that fails ends the task with its one `Error` event; there
/// is no separate failed state, so the owner sees one message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignInState {
    /// No stored sign-in works: the browser is needed. The UI asks "Sync Spotify opens your
    /// browser to sign in" with Continue and Cancel; the task waits for `Go` or `Cancel`.
    NeedsBrowser,
    /// The browser was opened; waiting for the owner to allow access there. `Cancel` ends it and
    /// frees the port.
    WaitingForBrowser,
    /// Signed in; the lists are being fetched (the `Lists` event follows).
    SignedIn,
    /// The macOS Keychain could not read or save the remembered sign-in; the reason in plain
    /// words. Sent at most once per run; the sync goes on.
    KeychainProblem(String),
}

/// An error for the error popup: what went wrong, and what to do about it, in plain words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErrorInfo {
    /// What went wrong.
    pub message: String,
    /// What the owner should do.
    pub advice: String,
}

/// The plan of a device sync or a Convert, shown in the step form's summary line before the owner
/// starts it: `N files, X GB to copy · M already there · Y GB free on <device>`. When
/// [`PlanSummary::can_start`] is false the summary says why in plain words and Enter is unavailable;
/// the form stays open so the owner can change a row and see a new plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanSummary {
    /// Files that will be written.
    pub files: usize,
    /// Bytes that will be written: exact for copies, duration times the preset's nominal bitrate
    /// for conversions (F10); see `estimated`.
    pub bytes: u64,
    /// Whether `bytes` includes an estimate (the plan converts), so the summary says "about".
    pub estimated: bool,
    /// Files left out because a song with that stem is already there in some format.
    pub already: usize,
    /// Free space where the files go; `None` when it is not known (Convert, From device).
    pub free_bytes: Option<u64>,
    /// Why this plan cannot start, in plain words (Convert: the destination is inside the library;
    /// Convert and Sync device: there is nothing to write); `None` when nothing stands in the way. Not enough room is
    /// [`PlanSummary::fits`], not a refusal.
    pub refusal: Option<String>,
}

impl PlanSummary {
    /// Whether the files fit. Unknown free space counts as fitting.
    #[must_use]
    pub fn fits(&self) -> bool {
        self.free_bytes.is_none_or(|free| self.bytes <= free)
    }

    /// Whether Enter may start this plan: nothing refuses it and the files fit.
    #[must_use]
    pub fn can_start(&self) -> bool {
        self.refusal.is_none() && self.fits()
    }
}

/// What happened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EventKind {
    /// Spotify sign-in state changed.
    SignIn(SignInState),
    /// The lists the owner can tick.
    Lists(Vec<ListChoice>),
    /// Spotify answered 429; the task ends. `wait` is from `Retry-After`, `None` when absent.
    RateLimited {
        /// How long Spotify asks the client to wait.
        wait: Option<Duration>,
    },
    /// Sync device: the mounted external or removable volumes found (sent on start, and again
    /// when a volume appears or goes, or after `r`). Empty means none.
    Devices(Vec<Device>),
    /// The playlists of one library (file stems), for the What tick list of Convert and Sync
    /// device (To device). Sent when the form opens, for the owner's own library, and again for
    /// the library asked for by `Offer::Playlists`; the last one received is the one on show.
    Playlists(Vec<String>),
    /// Sync device, From device: the device's top-level folders (names not starting with a dot),
    /// answering `Offer::Folders`.
    Folders(Vec<String>),
    /// The plan of a device sync or a Convert is ready.
    Plan(PlanSummary),
    /// The sync out to a player completed and its clean-up has run: the screen asks "Eject
    /// <device>?" (F10, F11).
    SyncCompleted {
        /// The player the sync went to.
        player: Device,
    },
    /// The task failed.
    Error(ErrorInfo),
    /// Something went wrong after the run's ending event (its last-run line could not be saved,
    /// the temporary folder could not be removed): shown to the owner, but it ends nothing.
    Problem(ErrorInfo),
}

/// One message from a task to the UI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    /// What happened.
    pub kind: EventKind,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plan_starts_when_it_fits_and_nothing_refuses_it() {
        let plan = |bytes, free_bytes| PlanSummary {
            files: 1,
            bytes,
            estimated: false,
            already: 0,
            free_bytes,
            refusal: None,
        };
        assert!(plan(10, Some(10)).can_start());
        assert!(!plan(11, Some(10)).fits());
        assert!(!plan(11, Some(10)).can_start());
        assert!(plan(u64::MAX, None).fits());
        let refused = PlanSummary {
            refusal: Some("no".into()),
            ..plan(0, None)
        };
        assert!(refused.fits());
        assert!(!refused.can_start());
    }
}
