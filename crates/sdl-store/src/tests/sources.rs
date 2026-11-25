//! Ticks, a library's sources and the keys a source has delivered (F14).

use std::path::PathBuf;

use sdl_core::{Format, SourceId, SourceKind};

use super::reconcile::{seen, tags};
use super::{OWN, TestResult, liked, list, playlist, song};
use crate::{SongSelection, Store};

#[test]
fn ticks_decide_which_sources_count_and_sources_read_back_with_their_ticks_and_keys() -> TestResult
{
    let store = Store::open_in_memory()?;
    let mut shouted = song("b");
    shouted.title = "SONG A".into();
    list(&store, &OWN, &liked(), &[song("a"), shouted])?;
    list(&store, &OWN, &playlist("pl", "Mix"), &[song("c")])?;
    assert_eq!(
        store.state(&OWN)?.sources.total(),
        2,
        "a and b are one song"
    );

    store.set_ticks(&OWN, &[playlist("pl", "Mix")])?;
    let sources = store.state(&OWN)?.sources;
    assert_eq!(
        sources.total(),
        1,
        "Liked Songs is unticked, so not counted"
    );
    let names: Vec<&str> = sources
        .lines
        .iter()
        .map(|line| line.name.as_str())
        .collect();
    assert_eq!(names, ["Mix"]);

    let known = store.sources(&OWN)?;
    let summary: Vec<(&str, SourceKind, &str, bool, Option<&str>)> = known
        .iter()
        .map(|info| {
            (
                info.source.id.0.as_str(),
                info.source.kind,
                info.source.name.as_str(),
                info.ticked,
                info.file_name.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        summary,
        [
            (
                "liked-songs",
                SourceKind::Liked,
                "Liked Songs",
                false,
                Some("Liked Songs.m3u8")
            ),
            (
                "pl",
                SourceKind::SpotifyPlaylist,
                "Mix",
                true,
                Some("Mix.m3u8")
            ),
        ]
    );

    let keys = store.delivered_keys(&OWN, &SourceId("liked-songs".into()))?;
    assert_eq!(keys, ["a", "b"]);
    Ok(())
}

#[test]
fn a_sources_songs_are_read_in_order_with_their_real_extension_and_a_taken_file_name_is_made_unique()
-> TestResult {
    let store = Store::open_in_memory()?;
    list(
        &store,
        &OWN,
        &playlist("pl", "Mix"),
        &[song("c"), song("a")],
    )?;
    list(&store, &OWN, &playlist("pl2", "mix"), &[song("a")])?;
    store.reconcile(
        &OWN,
        std::path::Path::new("/music/Me"),
        &[seen("Artist/Album/Song a.m4a", 10, 5, tags("Song a"))],
    )?;

    let mix = store.source_songs(&OWN, &SourceId("pl".into()))?;
    assert_eq!(mix.file_name, "Mix.m3u8");
    let songs: Vec<(PathBuf, Option<Format>)> = mix
        .songs
        .into_iter()
        .map(|song| (song.place, song.format))
        .collect();
    assert_eq!(
        songs,
        [
            (PathBuf::from("Artist/Album/Song c"), None),
            (PathBuf::from("Artist/Album/Song a"), Some(Format::M4a)),
        ]
    );

    let second = store.source_songs(&OWN, &SourceId("pl2".into()))?;
    assert_eq!(second.file_name, "mix (pl2).m3u8");
    Ok(())
}

#[test]
fn a_selection_gives_downloaded_songs_once_with_their_files_in_the_sources_order() -> TestResult {
    let store = Store::open_in_memory()?;
    list(
        &store,
        &OWN,
        &playlist("mix", "Mix"),
        &[song("c"), song("a")],
    )?;
    list(
        &store,
        &OWN,
        &playlist("other", "Other"),
        &[song("b"), song("a")],
    )?;
    store.reconcile(
        &OWN,
        std::path::Path::new("/music/Me"),
        &[
            seen("Artist/Album/Song a.opus", 10, 5, tags("Song a")),
            seen("Artist/Album/Song b.mp3", 10, 5, tags("Song b")),
        ],
    )?;
    let files = |selection: &SongSelection| -> Result<Vec<(String, Format)>, crate::StoreError> {
        Ok(store
            .select(&OWN, selection)?
            .into_iter()
            .map(|song| (song.file.to_string_lossy().into_owned(), song.format))
            .collect())
    };
    let a = (
        "/music/Me/Artist/Album/Song a.opus".to_owned(),
        Format::Opus,
    );
    let b = ("/music/Me/Artist/Album/Song b.mp3".to_owned(), Format::Mp3);
    let id = |text: &str| SourceId(text.into());

    assert_eq!(files(&SongSelection::Whole)?, [a.clone(), b.clone()]);
    assert_eq!(
        files(&SongSelection::Sources(vec![id("mix"), id("other")]))?,
        [a.clone(), b.clone()]
    );
    assert_eq!(
        files(&SongSelection::Sources(vec![id("other"), id("mix")]))?,
        [b, a.clone()]
    );
    assert_eq!(
        files(&SongSelection::Sources(vec![id("mix")]))?,
        [a],
        "c is not downloaded"
    );
    Ok(())
}
