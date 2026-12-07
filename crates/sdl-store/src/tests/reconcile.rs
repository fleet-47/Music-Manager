//! Bringing the store in line with the files seen in a library (F14).

use std::path::{Path, PathBuf};

use sdl_core::{DownloadOutcome, Format, GenreOutcome, ReviewChoice, Stage};

use super::{NOW, OWN, TestResult, liked, list, nothing, song};
use crate::{FileTags, KnownFile, SeenFile, Session, Store};

pub const ROOT: &str = "/music/Me";

/// A file of the library as the caller saw it, with its tags read.
pub fn seen(relative: &str, size: u64, modified: u64, tags: FileTags) -> SeenFile {
    SeenFile {
        path: Path::new(ROOT).join(relative),
        size,
        modified,
        tags: Some(tags),
    }
}

/// Tags of a file with no song ID and no genre.
pub fn tags(title: &str) -> FileTags {
    FileTags {
        song_id: None,
        title: title.into(),
        artists: vec!["Artist".into()],
        album: Some("Album".into()),
        has_genre: false,
    }
}

#[test]
fn a_file_at_the_place_of_a_wanted_held_or_failed_song_makes_it_downloaded() -> TestResult {
    let store = Store::open_in_memory()?;
    store.set_session(Session::LibrariesFound(vec![OWN]))?;
    assert!(nothing(&store.known_files(&OWN)?));
    list(&store, &OWN, &liked(), &[song("a"), song("b"), song("c")])?;
    let claimed = store.claim(Stage::Download, 2)?;
    let [a, b] = &claimed[..] else {
        return Err("expected two claims".into());
    };
    store.settle_download(
        &a.id,
        &DownloadOutcome::Held {
            candidates: Vec::new(),
            reason: "no result matched".into(),
        },
        NOW,
    )?;
    store.settle_download(
        &b.id,
        &DownloadOutcome::Failed {
            reason: "network".into(),
        },
        NOW,
    )?;

    store.reconcile(
        &OWN,
        Path::new(ROOT),
        &[
            seen("Artist/Album/Song a.opus", 10, 5, tags("Song a")),
            seen("Artist/Album/Song b.mp3", 20, 6, tags("Song b")),
            seen("Artist/Album/Song c.m4a", 30, 7, tags("Song c")),
        ],
    )?;

    let state = store.state(&OWN, NOW)?;
    assert_eq!(state.sources.counts.downloaded, 3);
    assert_eq!(state.sources.counts.queued, 0);
    assert_eq!(state.library.total(), 3);
    assert_eq!(
        store.known_files(&OWN)?,
        [
            KnownFile {
                path: PathBuf::from("/music/Me/Artist/Album/Song a.opus"),
                size: 10,
                modified: 5
            },
            KnownFile {
                path: PathBuf::from("/music/Me/Artist/Album/Song b.mp3"),
                size: 20,
                modified: 6
            },
            KnownFile {
                path: PathBuf::from("/music/Me/Artist/Album/Song c.m4a"),
                size: 30,
                modified: 7
            },
        ]
    );
    Ok(())
}

#[test]
fn a_file_the_store_has_no_song_for_becomes_a_downloaded_song_named_by_no_source() -> TestResult {
    let store = Store::open_in_memory()?;
    let with_genre = FileTags {
        has_genre: true,
        ..tags("Tagged")
    };
    store.reconcile(
        &OWN,
        Path::new(ROOT),
        &[
            seen("Artist/Album/Tagged.opus", 10, 5, with_genre),
            seen("Unsorted/old/Plain.mp3", 20, 6, tags("Plain")),
        ],
    )?;

    let state = store.state(&OWN, NOW)?;
    assert_eq!(state.library.total(), 2);
    assert_eq!(
        (state.library.genres.has, state.library.genres.waiting),
        (1, 1)
    );
    assert_eq!(state.sources.total(), 0, "no source names them");
    Ok(())
}

#[test]
fn a_file_carrying_a_songs_id_at_another_path_makes_that_song_follow_the_file() -> TestResult {
    let store = Store::open_in_memory()?;
    store.set_session(Session::LibrariesFound(vec![OWN]))?;
    list(&store, &OWN, &liked(), &[song("a")])?;
    let claimed = store.claim(Stage::Download, 1)?;
    let id = claimed.first().ok_or("nothing claimed")?.id.clone();
    store.settle_download(
        &id,
        &DownloadOutcome::Landed {
            path: "/music/Me/Artist/Album/Song a.opus".into(),
            format: Format::Opus,
            has_cover: true,
        },
        NOW,
    )?;

    let carrying = FileTags {
        song_id: Some(id),
        ..tags("Song a")
    };
    store.reconcile(
        &OWN,
        Path::new(ROOT),
        &[seen("Moved/Song a.opus", 10, 5, carrying)],
    )?;

    assert_eq!(
        store.state(&OWN, NOW)?.library.total(),
        1,
        "one song, not two"
    );
    let known: Vec<PathBuf> = store
        .known_files(&OWN)?
        .into_iter()
        .map(|file| file.path)
        .collect();
    assert_eq!(known, [PathBuf::from("/music/Me/Moved/Song a.opus")]);
    Ok(())
}

#[test]
fn a_downloaded_song_whose_file_was_not_seen_is_wanted_again_if_named_and_leaves_otherwise()
-> TestResult {
    let store = Store::open_in_memory()?;
    list(&store, &OWN, &liked(), &[song("a"), song("b")])?;
    store.reconcile(
        &OWN,
        Path::new(ROOT),
        &[
            seen("Artist/Album/Song a.opus", 10, 5, tags("Song a")),
            seen("Artist/Album/Song b.opus", 10, 5, tags("Song b")),
        ],
    )?;
    list(&store, &OWN, &liked(), &[song("a")])?;

    store.reconcile(&OWN, Path::new(ROOT), &[])?;
    let state = store.state(&OWN, NOW)?;
    assert_eq!(state.library.total(), 0);
    assert_eq!(
        state.sources.counts.queued, 1,
        "a is named by Liked Songs, b by none"
    );
    Ok(())
}

#[test]
fn a_song_already_none_found_stays_none_found_when_its_file_changed() -> TestResult {
    let store = Store::open_in_memory()?;
    store.set_session(Session::LibrariesFound(vec![OWN]))?;
    store.reconcile(
        &OWN,
        Path::new(ROOT),
        &[seen("Artist/Album/Song c.opus", 10, 5, tags("Song c"))],
    )?;
    for claimed in store.claim(Stage::Genre, 1)? {
        store.settle_genre(&claimed.id, GenreOutcome::NoneFound, NOW)?;
    }
    store.reconcile(
        &OWN,
        Path::new(ROOT),
        &[seen("Artist/Album/Song c.opus", 99, 8, tags("Song c"))],
    )?;

    let genres = store.state(&OWN, NOW)?.library.genres;
    assert_eq!((genres.none_found, genres.waiting, genres.has), (1, 0, 0));
    assert_eq!(
        store.known_files(&OWN)?.first().map(|file| file.size),
        Some(99)
    );
    Ok(())
}

#[test]
fn a_choice_for_a_song_no_longer_held_changes_nothing() -> TestResult {
    let store = Store::open_in_memory()?;
    store.set_session(Session::LibrariesFound(vec![OWN]))?;
    list(&store, &OWN, &liked(), &[song("a"), song("b")])?;
    let claimed = store.claim(Stage::Download, 2)?;
    for claim in &claimed {
        store.settle_download(
            &claim.id,
            &DownloadOutcome::Held {
                candidates: Vec::new(),
                reason: "no result matched".into(),
            },
            NOW,
        )?;
    }
    store.reconcile(
        &OWN,
        Path::new(ROOT),
        &[
            seen("Artist/Album/Song a.opus", 10, 5, tags("Song a")),
            seen("Artist/Album/Song b.opus", 10, 5, tags("Song b")),
        ],
    )?;
    let [a, b] = &claimed[..] else {
        return Err("expected two claims".into());
    };

    store.decide(
        &a.id,
        &ReviewChoice::PastedLink("https://music.youtube.com/watch?v=x".into()),
    )?;
    store.decide(&b.id, &ReviewChoice::Never)?;

    let state = store.state(&OWN, NOW)?;
    assert_eq!(state.sources.counts.downloaded, 2);
    assert_eq!(state.sources.counts.queued, 0);
    assert_eq!(state.library.total(), 2);
    Ok(())
}
