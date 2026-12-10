//! The state (F11): one value holding everything the home screen shows for the chosen library.
//! The runner publishes it over a `tokio::sync::watch` channel; the screen only reads it. Large
//! lists are `Arc<[T]>`, so cloning a state shares them.

use std::sync::Arc;

use crate::{
    Attention, Destination, DestinationChoice, DestinationId, Device, HeldSong, LibraryId,
    ListChoice, Notice, PlanSummary, SignInState, SourceId, SourceKind, WantedSong,
};

/// How many minutes of finished songs the state carries ([`Finished`]).
pub const FINISHED_MINUTES: usize = 30;

/// The songs a stage finished lately (F1): the store notes the time of each settle and the state
/// carries the counts. The screen draws them and keeps no history of its own.
///
/// Only a song a stage settled counts: a file found at start, a plan's scan and the one-time
/// import never do.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Finished {
    /// Songs finished in each of the last [`FINISHED_MINUTES`] minutes before the state was
    /// read, oldest first, so the last is the minute just gone. Empty when none finished in
    /// that time.
    pub per_minute: Arc<[u32]>,
}

impl Finished {
    /// The songs finished in the last five minutes: the rate is this over five, and the time
    /// left is the songs still to do over the rate (F1).
    #[must_use]
    pub fn in_last_five_minutes(&self) -> u64 {
        self.per_minute
            .iter()
            .rev()
            .take(5)
            .fold(0_u64, |sum, count| sum.saturating_add(u64::from(*count)))
    }
}

/// A library and the songs it holds (F12). Every library the store has a row for is listed,
/// also one with no songs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibrarySummary {
    /// Which library.
    pub id: LibraryId,
    /// Its name: its folder's name, never empty (the owner's is `my_library`).
    pub name: String,
    /// Its song total.
    pub songs: u64,
    /// Whether its folder was found at start (F12). While it is not, nothing downloads into it.
    pub reachable: bool,
}

/// The Sources card's songs by state (F1): `✓` downloaded, `⚑` held, `✗` failed, `⧗` queued.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SourceCounts {
    /// Downloaded songs.
    pub downloaded: u64,
    /// Songs held for review.
    pub held: u64,
    /// Failed songs.
    pub failed: u64,
    /// Songs wanted and not yet downloaded.
    pub queued: u64,
}

impl SourceCounts {
    /// The songs the four counts add up to.
    #[must_use]
    pub const fn total(&self) -> u64 {
        self.downloaded
            .saturating_add(self.held)
            .saturating_add(self.failed)
            .saturating_add(self.queued)
    }
}

/// One line of the Sources card: a source and how far its songs are (F1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceLine {
    /// The source's ID.
    pub id: SourceId,
    /// What kind of source it is.
    pub kind: SourceKind,
    /// Its name.
    pub name: String,
    /// The songs it names, by state.
    pub counts: SourceCounts,
    /// When it was last synced (seconds since the Unix epoch).
    pub last_sync: Option<u64>,
    /// Whether it is being listed now.
    pub being_listed: bool,
    /// While it is being listed: how far the listing has got.
    pub listed: Option<Listed>,
}

/// How far a listing has got (F4): the entries its pages have given so far, and how many the
/// source said it has, when it said.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Listed {
    /// Entries the pages have given so far, those that could not be read among them.
    pub entries: u64,
    /// The entries the source has, when known before the listing.
    pub of: Option<u64>,
}

/// The Sources card (F1).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SourcesCard {
    /// Songs by state.
    pub counts: SourceCounts,
    /// One line per ticked source and per collected source (F4).
    pub lines: Arc<[SourceLine]>,
    /// The songs the download stage has in hand.
    pub in_hand: Vec<WantedSong>,
    /// Whether downloads are paused.
    pub downloads_paused: bool,
    /// The songs the download stage landed lately.
    pub finished: Finished,
}

impl SourcesCard {
    /// The card's total: the songs the ticked sources name, which is its four counts added.
    #[must_use]
    pub const fn total(&self) -> u64 {
        self.counts.total()
    }
}

/// The Library card's songs by genre state (F1): `✓` has, `⧗` waiting, `∅` asked and none found.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LibraryGenres {
    /// Songs with their genre.
    pub has: u64,
    /// Songs waiting for it.
    pub waiting: u64,
    /// Songs asked for and none found.
    pub none_found: u64,
}

/// The Library card (F1).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LibraryCard {
    /// Songs by genre state.
    pub genres: LibraryGenres,
    /// The song the genre stage has in hand.
    pub in_hand: Option<WantedSong>,
    /// The songs the genre stage settled as found lately.
    pub finished: Finished,
    /// Whether the library's files are being read at start (F14), so its counts may still
    /// move.
    pub reading: bool,
}

impl LibraryCard {
    /// The card's total: the songs in the chosen library, which is its three states added.
    #[must_use]
    pub fn total(&self) -> u64 {
        let genres = &self.genres;
        genres
            .has
            .saturating_add(genres.waiting)
            .saturating_add(genres.none_found)
    }
}

/// One destination line of the Destinations card (F1, F10).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DestinationLine {
    /// The destination.
    pub destination: Destination,
    /// Whether a player is plugged in (a folder is never).
    pub plugged_in: bool,
    /// What is sent there and how, as last remembered (F10); the default for a destination
    /// never set up. The Destinations form opens with it.
    pub choice: DestinationChoice,
    /// The library last synced to it, when another than the chosen one: the form then says the
    /// two will be merged there.
    pub other_library: Option<String>,
    /// The songs its selection names.
    pub songs_in_selection: u64,
    /// The songs there, in any format.
    pub songs_there: u64,
    /// Free space, when known: a plugged-in player's now, else as last recorded.
    pub free_bytes: Option<u64>,
    /// Size of the volume, when known: a plugged-in player's now, else as last recorded.
    pub size_bytes: Option<u64>,
    /// When it was last synced (seconds since the Unix epoch).
    pub last_sync: Option<u64>,
    /// When what it holds was last scanned (seconds since the Unix epoch).
    pub last_scan: Option<u64>,
}

impl DestinationLine {
    /// The songs still to copy: the selection's songs less the songs there, never below zero (a
    /// destination can hold songs the selection does not name).
    #[must_use]
    pub fn to_copy(&self) -> u64 {
        self.songs_in_selection.saturating_sub(self.songs_there)
    }
}

/// The Destinations card (F1).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DestinationsCard {
    /// Each known player and folder.
    pub lines: Arc<[DestinationLine]>,
    /// Songs of the library waiting for a genre.
    pub waiting_for_genre: u64,
    /// Whether a sync out runs.
    pub sync_out_running: bool,
    /// How far the sync out that runs has got, once it has begun.
    pub sync_out: Option<SyncOutProgress>,
    /// The files sync outs wrote lately.
    pub finished: Finished,
}

/// How far a sync out has got (F10): where it goes, the files settled of the files it writes,
/// and the songs whose files are in hand.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncOutProgress {
    /// Where it goes.
    pub destination: DestinationId,
    /// Files settled: written, found there already, or failed.
    pub done: u64,
    /// Files it writes.
    pub total: u64,
    /// The songs whose files are being written now.
    pub in_hand: Vec<WantedSong>,
}

/// A tool the pipeline runs (F13).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    /// `yt-dlp`.
    YtDlp,
    /// `ffmpeg`.
    Ffmpeg,
    /// `deno`.
    Deno,
}

/// How a tools install ended, when it did not end well (F13).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallOutcome {
    /// Installed, but not on `PATH` yet: the app is to be started with `mise run tui`.
    NotOnPathYet,
    /// `mise` failed; what it said.
    Failed(String),
}

/// The tools check (F13).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ToolsStatus {
    /// The tools not found on `PATH`.
    pub missing: Vec<Tool>,
    /// How the last install ended; `None` when none ended badly.
    pub install: Option<InstallOutcome>,
    /// Whether an install runs now.
    pub installing: bool,
}

/// The Sources form while it is open (F4): the sign-in step and the lists to tick.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourcesForm {
    /// Where the sign-in is.
    pub sign_in: SignInState,
    /// Liked Songs, each owned playlist and each saved link playlist, with counts.
    pub lists: Arc<[ListChoice]>,
    /// The top-level folders of the player chosen under Import from
    /// ([`crate::Command::ChooseImportPlayer`]); empty when none is chosen.
    pub folders: Arc<[String]>,
}

/// The plan of a destination's sync as the Destinations form shows it (F10).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlanStatus {
    /// It is being worked out.
    Working,
    /// It is ready.
    Ready(PlanSummary),
}

/// The Destinations form while it is open (F10).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DestinationsForm {
    /// The playlists of the chosen library, by file stem.
    pub playlists: Arc<[String]>,
    /// A player's top-level folders.
    pub folders: Arc<[String]>,
    /// The plan for the destination and choices on show; `None` before one is asked for.
    pub plan: Option<PlanStatus>,
}

/// The songs of Review or of the attention list while it is open (F1, F8).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SongList {
    /// Review: held songs with candidates.
    Review(Arc<[HeldSong]>),
    /// The attention list: held and failed songs with reasons.
    Attention(Arc<[Attention]>),
}

/// Everything the home screen shows for the chosen library (F11).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct State {
    /// The chosen library.
    pub chosen: LibraryId,
    /// The libraries and their song totals.
    pub libraries: Arc<[LibrarySummary]>,
    /// The players plugged in right now, mounted or not.
    pub players: Arc<[Device]>,
    /// The Sources card.
    pub sources: SourcesCard,
    /// The Library card.
    pub library: LibraryCard,
    /// The Destinations card.
    pub destinations: DestinationsCard,
    /// The tools check.
    pub tools: ToolsStatus,
    /// The Sources form, while open.
    pub sources_form: Option<SourcesForm>,
    /// The Destinations form, while open.
    pub destinations_form: Option<DestinationsForm>,
    /// Review's or the attention list's songs, while open.
    pub songs_open: Option<SongList>,
    /// The player offered for eject.
    pub eject: Option<Device>,
    /// Whether an eject runs now.
    pub ejecting: bool,
    /// The notices, oldest first.
    pub notices: Vec<Notice>,
}
