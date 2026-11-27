//! Tests at the store's public calls only (spec "Tests"): a store in memory, or in a temp
//! folder where a file matters. No test reads a table.

use sdl_core::{Entry, LibraryId, Page, Route, Source, SourceId, SourceKind, WantedSong};

use crate::Store;

mod claims;
mod destinations;
mod import;
mod listing;
mod reconcile;
mod session;
mod settings;
mod sources;

pub type TestResult = Result<(), Box<dyn std::error::Error>>;

pub const OWN: LibraryId = LibraryId::Own;

/// The time the old tests read the state at.
pub const NOW: u64 = 10_000;

/// Whether `items` holds nothing.
pub fn nothing<T>(items: &[T]) -> bool {
    items.is_empty()
}

/// A Spotify song whose place is `Artist/Album/Song <key>`.
pub fn song(key: &str) -> WantedSong {
    WantedSong {
        source: sdl_core::SongSource::Spotify {
            track_id: key.into(),
        },
        title: format!("Song {key}"),
        artists: vec!["Artist".into()],
        album: Some("Album".into()),
        album_artist: None,
        track_number: None,
        disc_number: None,
        date: None,
        isrc: None,
        duration: None,
        cover_url: None,
    }
}

pub fn page(songs: &[WantedSong]) -> Page {
    Page {
        entries: songs
            .iter()
            .map(|song| Entry::Wanted {
                song: Box::new(song.clone()),
                route: Route::Search,
            })
            .collect(),
        unreadable: 0,
    }
}

pub fn liked() -> Source {
    Source {
        id: SourceId(sdl_core::LIKED_SONGS_ID.into()),
        kind: SourceKind::Liked,
        name: sdl_core::LIKED_SONGS_NAME.into(),
        address: None,
    }
}

/// Lists `songs` as one finished listing of `source`.
pub fn list(
    store: &Store,
    library: &LibraryId,
    source: &Source,
    songs: &[WantedSong],
) -> Result<(), crate::StoreError> {
    let mut listing = store.begin_listing(library, source)?;
    listing.add_page(&page(songs))?;
    listing.finish(1_000)
}

#[test]
fn a_store_opened_in_memory_is_empty() -> TestResult {
    let store = Store::open_in_memory()?;
    let state = store.state(&OWN, NOW)?;
    assert_eq!(state.chosen, LibraryId::Own);
    assert_eq!(state.sources.total(), 0);
    assert_eq!(state.sources.counts.queued, 0);
    assert_eq!(state.library.total(), 0);
    assert!(nothing(&state.sources.lines));
    assert!(nothing(&state.destinations.lines));
    assert!(nothing(&state.notices));
    Ok(())
}

pub fn playlist(id: &str, name: &str) -> Source {
    Source {
        id: SourceId(id.into()),
        kind: SourceKind::SpotifyPlaylist,
        name: name.into(),
        address: None,
    }
}

pub fn links() -> Source {
    Source {
        id: SourceId("links".into()),
        kind: SourceKind::SingleLinks,
        name: "Links".into(),
        address: None,
    }
}

/// A page of songs each with its own route.
pub fn routed_page(songs: &[(WantedSong, Route)]) -> Page {
    Page {
        entries: songs
            .iter()
            .map(|(song, route)| Entry::Wanted {
                song: Box::new(song.clone()),
                route: route.clone(),
            })
            .collect(),
        unreadable: 0,
    }
}

/// Lists `songs` with their routes as one finished listing of `source`.
pub fn list_routed(
    store: &Store,
    library: &LibraryId,
    source: &Source,
    songs: &[(WantedSong, Route)],
) -> Result<(), crate::StoreError> {
    let mut listing = store.begin_listing(library, source)?;
    listing.add_page(&routed_page(songs))?;
    listing.finish(1_000)
}
