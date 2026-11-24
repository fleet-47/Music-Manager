//! The snapshot (F11): one value holding everything the home screen shows for the chosen library.
//! The runner publishes it over a `tokio::sync::watch` channel; the screen only reads it.

use crate::{Destination, Format, LibraryId, SourceKind};

/// A library and the songs it holds (F12).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibrarySummary {
    /// Which library.
    pub id: LibraryId,
    /// Its name.
    pub name: String,
    /// Its song total.
    pub songs: u64,
}

/// The Sources card's songs by state (F1): `✓` downloaded, `⚑` held, `✗` failed, `○` queued.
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

/// One line of the Sources card: a source and how far its songs are (F1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceLine {
    /// What kind of source it is.
    pub kind: SourceKind,
    /// Its name.
    pub name: String,
    /// The songs it names.
    pub songs: u64,
    /// Of those, downloaded.
    pub downloaded: u64,
    /// Of those, held for review.
    pub held: u64,
}

/// The Sources card (F1).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SourcesCard {
    /// Songs by state.
    pub counts: SourceCounts,
    /// One line per ticked source.
    pub lines: Vec<SourceLine>,
    /// What its worker is doing now (`Listing Liked Songs`, the song in hand).
    pub doing: Option<String>,
}

impl SourcesCard {
    /// The card's total: the songs the ticked sources name, which is its four counts added.
    #[must_use]
    pub fn total(&self) -> u64 {
        let counts = &self.counts;
        counts
            .downloaded
            .saturating_add(counts.held)
            .saturating_add(counts.failed)
            .saturating_add(counts.queued)
    }
}

/// The Library card's songs by genre state (F1): `✦` has, `✧` waiting, `⊘` asked and none found.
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
    /// What the genre worker is doing now.
    pub doing: Option<String>,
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
    /// The format sent there; `None` copies as is.
    pub format: Option<Format>,
    /// The songs its selection names.
    pub songs_in_selection: u64,
    /// The songs there, in any format.
    pub songs_there: u64,
    /// Free space, when known.
    pub free_bytes: Option<u64>,
    /// Size of the volume, when known.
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
    pub lines: Vec<DestinationLine>,
    /// Songs of the library waiting for a genre.
    pub waiting_for_genre: u64,
    /// What a sync out is doing now.
    pub doing: Option<String>,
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
}

/// Everything the home screen shows for the chosen library (F11).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Snapshot {
    /// The chosen library.
    pub chosen: LibraryId,
    /// The libraries and their song totals.
    pub libraries: Vec<LibrarySummary>,
    /// The Sources card.
    pub sources: SourcesCard,
    /// The Library card.
    pub library: LibraryCard,
    /// The Destinations card.
    pub destinations: DestinationsCard,
    /// Whether downloads are paused.
    pub downloads_paused: bool,
    /// The tools check.
    pub tools: ToolsStatus,
}
