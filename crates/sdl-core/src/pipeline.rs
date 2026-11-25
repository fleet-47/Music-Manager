//! The types songs move through the pipeline as (F3, F4, F8, F11, F14).

use std::path::PathBuf;

use futures::stream::BoxStream;

use crate::{Candidate, ErrorInfo, Format, LibraryId, WantedSong};

/// A song's ID in the store (F14): a random UUID minted by the store, written into the file's
/// `SDL_ID` tag (F6).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SongId(pub String);

/// A source's ID (F4): [`crate::LIKED_SONGS_ID`], a Spotify playlist ID, a saved link playlist's ID,
/// or a fixed ID for the single-links source and for a player.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SourceId(pub String);

/// What kind of answer a source gives to "what do you list" (F4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SourceKind {
    /// Spotify Liked Songs.
    Liked,
    /// A Spotify playlist the owner owns.
    SpotifyPlaylist,
    /// A saved link playlist (F5).
    LinkPlaylist,
    /// The single links pasted so far, the one `Links` source of a library (F5).
    SingleLinks,
    /// A plugged-in player the library was imported from (F4).
    Player,
}

impl SourceKind {
    /// Whether the source is *collected* (F4): the single links and a player only ever gain
    /// songs, are always counted, and are never offered for ticking. Every other kind is
    /// *listed*: listed whole at each sync, and ticked or not.
    #[must_use]
    pub const fn is_collected(self) -> bool {
        matches!(self, Self::SingleLinks | Self::Player)
    }
}

/// Anything that names songs for a library (F4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    /// The source's ID.
    pub id: SourceId,
    /// What kind of source it is.
    pub kind: SourceKind,
    /// Its name: a playlist's name, which also names its playlist file (F7).
    pub name: String,
    /// The address a saved link playlist is listed from again at every sync (F5); `None` for
    /// every other kind.
    pub address: Option<String>,
}

/// One entry of a [`Page`], in the source's order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Entry {
    /// A song the source names, with what it knows of it and how its audio is got.
    Wanted {
        /// What the source knows of the song.
        song: Box<WantedSong>,
        /// How its audio is got (F3). The source alone decides it; the store keeps it and
        /// [`Claimed::route`] hands it back.
        route: Route,
    },
    /// Only the key of a song the source delivered before and did not read again (F5).
    Delivered(String),
}

impl Entry {
    /// The entry's identity (F8): [`WantedSong::key`] of a wanted song, the stored key of a
    /// delivered one.
    #[must_use]
    pub fn key(&self) -> &str {
        match self {
            Self::Wanted { song, .. } => song.key(),
            Self::Delivered(key) => key,
        }
    }
}

/// The next entries a source lists, in order, and how many entries could not be read (F4).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Page {
    /// The entries, in the source's order.
    pub entries: Vec<Entry>,
    /// How many entries could not be read.
    pub unreadable: usize,
}

/// A source's answer to "what do you list": a stream of pages that an error ends (F4). The error
/// is the notice that ends the listing.
pub type Pages = BoxStream<'static, Result<Page, ErrorInfo>>;

/// A stage of the pipeline that claims songs from the store (F11).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Stage {
    /// Intake: wanted songs become files in the library (F3).
    Download,
    /// Genre: downloaded songs get their genre and totals (F6).
    Genre,
}

/// The way a claimed song is to be got (F3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Route {
    /// Match the wanted song on `YouTube` Music, then download the match.
    Search,
    /// Download the given link as Opus, with no matching: a `music.youtube.com` item, a chosen
    /// candidate, or a link pasted in review.
    Link {
        /// The address to download.
        url: String,
    },
    /// Use the given link's own audio as served (F3: only when chosen in review).
    LinkAudio {
        /// The address to download.
        url: String,
    },
    /// Copy this file, which is on a player (F10's import). The file keeps its own tags; only
    /// the song's ID is added.
    File {
        /// The file's full path on the mounted player.
        path: PathBuf,
    },
}

/// A song a stage has been given and holds until it settles or releases it (F14).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Claimed {
    /// The song's ID.
    pub id: SongId,
    /// The library it belongs to.
    pub library: LibraryId,
    /// What is wanted.
    pub song: WantedSong,
    /// How to get it.
    pub route: Route,
}

/// How intake ended for one song (F3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DownloadOutcome {
    /// The file is in the library.
    Landed {
        /// Where the file is.
        path: PathBuf,
        /// Its real format.
        format: Format,
        /// Whether it carries a cover.
        has_cover: bool,
    },
    /// No candidate passed: the song waits for review.
    Held {
        /// The candidates found, up to 5.
        candidates: Vec<Candidate>,
        /// Why nothing passed, in plain words.
        reason: String,
    },
    /// The song could not be got.
    Failed {
        /// Why, in plain words.
        reason: String,
    },
}

/// How the genre job ended for one song (F6).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GenreOutcome {
    /// A genre was written.
    Found,
    /// `MusicBrainz` answered without a genre, or the song has no ISRC to ask with.
    NoneFound,
    /// The file is no longer in the library.
    FileGone,
    /// The request or the write failed; the song is asked again later.
    TryLater,
}

/// What the owner chose for a held song in review (F8).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReviewChoice {
    /// Download this candidate.
    Candidate(Candidate),
    /// Use the link's own audio (only for a song that came from a link).
    OwnAudio,
    /// Use the audio of this pasted link, with the wanted song's tags.
    PastedLink(String),
    /// Decide later: nothing changes.
    Later,
    /// Never download: the song leaves the store and its key is remembered for the library.
    Never,
}

/// A held song as Review reads it (F8).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeldSong {
    /// The song's ID.
    pub id: SongId,
    /// What was wanted.
    pub song: WantedSong,
    /// The sources that name it.
    pub sources: Vec<Source>,
    /// The candidates found, up to 5.
    pub candidates: Vec<Candidate>,
    /// Why nothing passed, in plain words.
    pub reason: String,
}

/// Why a song is in the attention list; the screen colours it (held yellow, failed red).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttentionKind {
    /// Held for review.
    Held,
    /// Failed.
    Failed,
}

/// A held or failed song in the attention list (F1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attention {
    /// Held or failed.
    pub kind: AttentionKind,
    /// Song title.
    pub title: String,
    /// Artist (empty when the song has none).
    pub artist: String,
    /// Plain reason, a sentence that wraps.
    pub reason: String,
}
