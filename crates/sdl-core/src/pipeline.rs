//! The types songs move through the pipeline as (F3, F4, F8, F11, F14).

use std::path::PathBuf;

use crate::{Candidate, Format, LibraryId, WantedSong};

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

/// Anything that names songs for a library (F4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    /// The source's ID.
    pub id: SourceId,
    /// What kind of source it is.
    pub kind: SourceKind,
    /// Its name: a playlist's name, which also names its playlist file (F7).
    pub name: String,
}

/// One entry of a [`Listing`], in the source's order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ListingEntry {
    /// A song the source names, with what it knows of it.
    Wanted(Box<WantedSong>),
    /// Only the key of a song the source delivered before and did not read again (F5).
    Delivered(String),
}

impl ListingEntry {
    /// The entry's identity (F8): [`WantedSong::key`] of a wanted song, the stored key of a
    /// delivered one.
    #[must_use]
    pub fn key(&self) -> &str {
        match self {
            Self::Wanted(song) => song.key(),
            Self::Delivered(key) => key,
        }
    }
}

/// What a source answered when asked what it lists: the source and its entries in order (F4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listing {
    /// The source asked.
    pub source: Source,
    /// Its songs, in the source's order.
    pub entries: Vec<ListingEntry>,
}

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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{SongSource, WantedSong};

    fn wanted(source: SongSource) -> WantedSong {
        WantedSong {
            source,
            title: "T".into(),
            artists: Vec::new(),
            album: None,
            album_artist: None,
            track_number: None,
            disc_number: None,
            date: None,
            isrc: None,
            duration: None,
            cover_url: None,
        }
    }

    fn link(item_url: &str, video_id: &str) -> ListingEntry {
        ListingEntry::Wanted(Box::new(wanted(SongSource::Link {
            item_url: item_url.into(),
            video_id: video_id.into(),
            direct: false,
        })))
    }

    #[test]
    fn a_listing_entry_is_known_by_spotify_id_video_id_or_item_url() {
        let spotify = ListingEntry::Wanted(Box::new(wanted(SongSource::Spotify {
            track_id: "4uLU6hMCjMI75M1A2tKUQC".into(),
        })));
        assert_eq!(spotify.key(), "4uLU6hMCjMI75M1A2tKUQC");
        assert_eq!(
            link("https://www.youtube.com/watch?v=dQw4w9WgXcQ", "dQw4w9WgXcQ").key(),
            "dQw4w9WgXcQ"
        );
        assert_eq!(
            link(
                "https://music.youtube.com/watch?v=dQw4w9WgXcQ",
                "dQw4w9WgXcQ"
            )
            .key(),
            "dQw4w9WgXcQ"
        );
        assert_eq!(
            link("https://soundcloud.com/a/b", "").key(),
            "https://soundcloud.com/a/b"
        );
        assert_eq!(
            ListingEntry::Delivered("dQw4w9WgXcQ".into()).key(),
            "dQw4w9WgXcQ"
        );
    }
}
