//! Plain types the state holds: Spotify lists, the sign-in step, notices and the plan summary.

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

/// Where the Spotify sign-in is, as the Sources form shows it (F4). A sign-in that fails is a
/// notice, not a step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignInState {
    /// The form has just opened: the stored sign-in is being tried. The form shows a busy line.
    Checking,
    /// No stored sign-in works: the browser is needed. The form says "Sync opens your browser to
    /// sign in", with Continue and Cancel.
    NeedsBrowser,
    /// The browser was opened; waiting for the owner to allow access there. Cancelling ends it
    /// and frees the port.
    WaitingForBrowser,
    /// Signed in. The lists are being fetched while [`crate::SourcesForm::lists`] is empty
    /// (Liked Songs is always one of them once they arrive).
    SignedIn,
}

/// A notice for the notice popup: what went wrong, and what to do about it, in plain words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErrorInfo {
    /// What went wrong.
    pub message: String,
    /// What the owner should do.
    pub advice: String,
}

/// What kind of notice it is, so the screen can title it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum NoticeKind {
    /// Something went wrong.
    #[default]
    Problem,
    /// Spotify's rate limit was reached and the sync stopped (F4).
    RateLimit,
    /// Entries a source could not read were left out (F4).
    Skipped,
}

/// A notice as the state holds it: the store numbers each one when it is added, so the screen
/// can say which one it dismisses and never mistakes a newer notice for the one it closed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    /// The notice's number: unique for this run of the app, rising with each notice added.
    pub id: u64,
    /// What kind of notice it is.
    pub kind: NoticeKind,
    /// What went wrong and what to do.
    pub info: ErrorInfo,
}

/// The plan of a sync out to a destination, shown in the Destinations form's summary line before the owner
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
    /// Chosen songs left out because their file is not in the library any more (F10).
    pub missing: usize,
    /// Free space where the files go; `None` when it is not known (a folder).
    pub free_bytes: Option<u64>,
    /// Why this plan cannot start, in plain words (a folder inside `music_root`; nothing to
    /// write); `None` when nothing stands in the way. Not enough room is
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
            missing: 0,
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
