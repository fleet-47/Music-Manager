//! The one-time import of the old settings files (F14).

use std::path::Path;

use sdl_core::{DestinationKind, Format, LibraryId, SourceKind};

use super::reconcile::{seen, tags};
use super::{NOW, OWN, TestResult, liked, list, nothing, song};
use crate::Store;

const STATE: &str = r#"
ticked_lists = ["liked-songs", "37i9dQZF1DX"]
last_device = "AAAA-BBBB"
never = ["track1", { key = "t2", library = "Sam" }]

[convert]
format = "m4a"
quality = "medium"
keep_cover = true
destination = "/out/Converted"

[devices.AAAA-BBBB]
name = "SNOWSKY"
last_synced = "Sam"
format = "mp3"
quality = "small"
keep_cover = false

[devices.AAAA-BBBB.what]
whole_library = true

[last_run.sync_spotify]
line = "12 added"
at = 5
"#;

#[test]
fn an_old_state_file_becomes_ticked_sources_never_keys_and_destinations() -> TestResult {
    let folder = tempfile::tempdir()?;
    std::fs::write(folder.path().join("state.toml"), STATE)?;
    let store = Store::open_in_memory()?;
    store.import_old_files(folder.path())?;

    let sources: Vec<(String, SourceKind, bool)> = store
        .sources(&OWN)?
        .into_iter()
        .map(|info| (info.source.id.0, info.source.kind, info.ticked))
        .collect();
    assert_eq!(
        sources,
        [
            ("liked-songs".to_owned(), SourceKind::Liked, true),
            ("37i9dQZF1DX".to_owned(), SourceKind::SpotifyPlaylist, true),
        ]
    );

    list(&store, &OWN, &liked(), &[song("track1"), song("t2")])?;
    assert_eq!(
        store.state(&OWN, NOW)?.sources.total(),
        1,
        "track1 is never, for the owner's library"
    );
    let sam = LibraryId::Other("Sam".into());
    list(&store, &sam, &liked(), &[song("track1"), song("t2")])?;
    assert_eq!(
        store.state(&sam, NOW)?.sources.total(),
        1,
        "t2 is never, for Sam's library"
    );

    let lines = store.state(&OWN, NOW)?.destinations.lines;
    let summary: Vec<(String, DestinationKind, String, Option<Format>)> = lines
        .iter()
        .map(|line| {
            (
                line.destination.id.0.clone(),
                line.destination.kind,
                line.destination.name.clone(),
                line.choice.format,
            )
        })
        .collect();
    assert_eq!(
        summary,
        [
            (
                "AAAA-BBBB".to_owned(),
                DestinationKind::Player,
                "SNOWSKY".to_owned(),
                Some(Format::Mp3)
            ),
            (
                "/out/Converted".to_owned(),
                DestinationKind::Folder,
                "Converted".to_owned(),
                Some(Format::M4a)
            ),
        ]
    );

    assert!(folder.path().join("state.toml.imported").is_file());
    assert!(!folder.path().join("state.toml").exists());
    Ok(())
}

const REVIEW: &str = r#"
[[held]]
reason = "no result matched"
from = ["Liked Songs"]
from_files = ["Liked Songs.m3u8"]

[held.song]
title = "Held title"
artists = ["Held artist"]
album = "Held album"

[held.song.source]
kind = "spotify"
track_id = "held1"

[[held.candidates]]
video_id = "v1"
title = "Held title (live)"
artists = ["Held artist"]
"#;

const PENDING: &str = r#"
[[pending]]
asked = true

[pending.song]
title = "Asked"
artists = ["Artist"]
album = "Album"

[pending.song.source]
kind = "spotify"
track_id = "p1"

[[pending]]

[pending.song]
title = "Waiting"
artists = ["Artist"]
album = "Album"

[pending.song.source]
kind = "spotify"
track_id = "p2"
"#;

#[test]
fn an_old_review_file_becomes_held_songs_and_an_old_queue_becomes_genre_states() -> TestResult {
    let folder = tempfile::tempdir()?;
    std::fs::write(
        folder.path().join("state.toml"),
        "ticked_lists = [\"liked-songs\"]\n",
    )?;
    std::fs::write(folder.path().join("review.toml"), REVIEW)?;
    std::fs::write(folder.path().join("pending_enrichment.toml"), PENDING)?;
    let store = Store::open_in_memory()?;
    store.import_old_files(folder.path())?;

    let held = store.held(&OWN, None)?;
    let [only] = &held[..] else {
        return Err("expected one held song".into());
    };
    assert_eq!(only.song.title, "Held title");
    assert_eq!(only.reason, "no result matched");
    assert_eq!(only.candidates.len(), 1);
    assert_eq!(only.candidates[0].video_id, "v1");
    let names: Vec<&str> = only
        .sources
        .iter()
        .map(|source| source.name.as_str())
        .collect();
    assert_eq!(names, ["Liked Songs"]);

    store.reconcile(
        &OWN,
        Path::new("/music/Me"),
        &[
            seen("Artist/Album/Asked.opus", 10, 5, tags("Asked")),
            seen("Artist/Album/Waiting.opus", 10, 5, tags("Waiting")),
        ],
    )?;
    let genres = store.state(&OWN, NOW)?.library.genres;
    assert_eq!(
        (genres.none_found, genres.waiting),
        (1, 1),
        "asked is none found"
    );

    for name in ["state.toml", "review.toml", "pending_enrichment.toml"] {
        assert!(
            folder.path().join(format!("{name}.imported")).is_file(),
            "{name}"
        );
        assert!(!folder.path().join(name).exists(), "{name}");
    }
    Ok(())
}

#[test]
fn a_file_that_cannot_be_read_stops_the_import_and_nothing_is_renamed() -> TestResult {
    let folder = tempfile::tempdir()?;
    std::fs::write(
        folder.path().join("state.toml"),
        "ticked_lists = [\"liked-songs\"]\n",
    )?;
    std::fs::write(folder.path().join("review.toml"), "held = 3")?;
    let store = Store::open_in_memory()?;

    let error = store
        .import_old_files(folder.path())
        .err()
        .ok_or("expected an error")?;
    assert!(error.to_string().contains("review.toml"), "{error}");
    assert!(folder.path().join("state.toml").is_file());
    assert!(folder.path().join("review.toml").is_file());
    assert!(!folder.path().join("state.toml.imported").exists());
    assert!(nothing(&store.sources(&OWN)?), "nothing was imported");
    Ok(())
}

const REVIEW_LINKS: &str = r#"
[[held]]
library = "Sam"
reason = "no result matched"

[held.song]
title = "From a link"
artists = ["Link artist"]

[held.song.source]
kind = "link"
item_url = "https://example.test/watch?v=plain"
video_id = "plain"
direct = false

[[held]]
library = "Sam"
reason = "no result matched"

[held.song]
title = "From music.youtube.com"
artists = ["Link artist"]

[held.song.source]
kind = "link"
item_url = "https://music.youtube.com/watch?v=abc"
video_id = "abc"
direct = true
"#;

#[test]
fn an_old_review_file_with_held_link_songs_is_still_imported_into_their_library() -> TestResult {
    let folder = tempfile::tempdir()?;
    std::fs::write(folder.path().join("review.toml"), REVIEW_LINKS)?;
    let store = Store::open_in_memory()?;
    store.import_old_files(folder.path())?;

    let sam = LibraryId::Other("Sam".into());
    let titles: Vec<String> = store
        .held(&sam, None)?
        .into_iter()
        .map(|held| held.song.title)
        .collect();
    assert_eq!(titles, ["From a link", "From music.youtube.com"]);
    let libraries: Vec<String> = store
        .state(&OWN, NOW)?
        .libraries
        .iter()
        .map(|library| library.name.clone())
        .collect();
    assert_eq!(libraries, ["Sam"], "a library the import met is saved");
    Ok(())
}
