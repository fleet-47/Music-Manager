//! Claiming, releasing and settling songs for the stages (F14).

use std::time::Duration;

use sdl_core::{
    AttentionKind, Candidate, DownloadOutcome, Format, GenreOutcome, LibraryId, ReviewChoice,
    Route, SongId, SongSource, SourceId, Stage, WantedSong,
};

use super::{OWN, TestResult, liked, list, nothing, playlist, song};
use crate::Store;

#[test]
fn the_download_stage_is_given_the_oldest_wanted_songs_of_ticked_sources_once() -> TestResult {
    let store = Store::open_in_memory()?;
    list(&store, &OWN, &liked(), &[song("a"), song("b"), song("c")])?;
    list(&store, &OWN, &playlist("pl", "Other"), &[song("d")])?;
    store.set_ticks(&OWN, &[liked()])?;

    let first = store.claim(Stage::Download, 2)?;
    let titles: Vec<&str> = first
        .iter()
        .map(|claimed| claimed.song.title.as_str())
        .collect();
    assert_eq!(titles, ["Song a", "Song b"]);
    assert!(first.iter().all(|claimed| claimed.route == Route::Search));
    assert!(first.iter().all(|claimed| claimed.library == OWN));
    let in_hand: Vec<String> = store
        .state(&OWN)?
        .sources
        .in_hand
        .iter()
        .map(|song| song.title.clone())
        .collect();
    assert_eq!(in_hand, ["Song a", "Song b"]);

    let rest = store.claim(Stage::Download, 5)?;
    let titles: Vec<&str> = rest
        .iter()
        .map(|claimed| claimed.song.title.as_str())
        .collect();
    assert_eq!(
        titles,
        ["Song c"],
        "a and b are in hand, d's source is unticked"
    );

    let a: SongId = first.first().ok_or("nothing claimed")?.id.clone();
    store.release(&a)?;
    let again = store.claim(Stage::Download, 5)?;
    let titles: Vec<&str> = again
        .iter()
        .map(|claimed| claimed.song.title.as_str())
        .collect();
    assert_eq!(titles, ["Song a"]);
    Ok(())
}

#[test]
fn a_landed_download_is_downloaded_and_waits_for_its_genre() -> TestResult {
    let store = Store::open_in_memory()?;
    list(&store, &OWN, &liked(), &[song("a")])?;
    let claimed = store.claim(Stage::Download, 1)?;
    let id = &claimed.first().ok_or("nothing claimed")?.id;
    store.settle_download(
        id,
        &DownloadOutcome::Landed {
            path: "/music/Artist/Album/Song a.opus".into(),
            format: Format::Opus,
            has_cover: true,
        },
    )?;

    let state = store.state(&OWN)?;
    assert_eq!(state.sources.counts.downloaded, 1);
    assert_eq!(state.sources.counts.queued, 0);
    assert!(nothing(&state.sources.in_hand));
    assert_eq!(state.library.total(), 1);
    assert_eq!(state.library.genres.waiting, 1);
    Ok(())
}

#[test]
fn a_downloaded_song_stays_when_no_source_names_it_any_more() -> TestResult {
    let store = Store::open_in_memory()?;
    list(&store, &OWN, &liked(), &[song("a"), song("b")])?;
    for claimed in store.claim(Stage::Download, 1)? {
        store.settle_download(
            &claimed.id,
            &DownloadOutcome::Landed {
                path: "/music/Artist/Album/Song a.opus".into(),
                format: Format::Opus,
                has_cover: false,
            },
        )?;
    }
    list(&store, &OWN, &liked(), &[])?;

    let state = store.state(&OWN)?;
    assert_eq!(state.library.total(), 1, "the downloaded song stays");
    assert_eq!(state.sources.total(), 0);
    Ok(())
}

fn candidate(video_id: &str) -> Candidate {
    Candidate {
        video_id: video_id.into(),
        title: "Song a (live)".into(),
        artists: vec!["Artist".into()],
        album: None,
        duration: Some(Duration::from_secs(250)),
    }
}

#[test]
fn a_held_download_keeps_its_candidates_and_reason_and_is_counted_held() -> TestResult {
    let store = Store::open_in_memory()?;
    list(&store, &OWN, &liked(), &[song("a")])?;
    list(
        &store,
        &OWN,
        &playlist("pl", "Mix"),
        &[song("a"), song("b")],
    )?;
    let claimed = store.claim(Stage::Download, 1)?;
    let id = &claimed.first().ok_or("nothing claimed")?.id;
    store.settle_download(
        id,
        &DownloadOutcome::Held {
            candidates: vec![candidate("v1"), candidate("v2")],
            reason: "no result matched".into(),
        },
    )?;

    let all = store.held(&OWN, None)?;
    let [held] = &all[..] else {
        return Err("expected one held song".into());
    };
    assert_eq!(held.song.title, "Song a");
    assert_eq!(held.reason, "no result matched");
    assert_eq!(held.candidates, [candidate("v1"), candidate("v2")]);
    let names: Vec<&str> = held
        .sources
        .iter()
        .map(|source| source.name.as_str())
        .collect();
    assert_eq!(names, ["Liked Songs", "Mix"]);

    assert_eq!(store.held(&OWN, Some(&SourceId("pl".into())))?.len(), 1);
    assert_eq!(store.held(&OWN, Some(&SourceId("other".into())))?.len(), 0);

    let sources = store.state(&OWN)?.sources;
    assert_eq!(sources.counts.held, 1);
    let held_per_line: Vec<u64> = sources.lines.iter().map(|line| line.counts.held).collect();
    assert_eq!(held_per_line, [1, 1]);
    Ok(())
}

#[test]
fn a_failed_download_keeps_its_reason_and_a_later_page_makes_it_wanted_again() -> TestResult {
    let store = Store::open_in_memory()?;
    list(&store, &OWN, &liked(), &[song("a"), song("b")])?;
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
    )?;
    store.settle_download(
        &b.id,
        &DownloadOutcome::Failed {
            reason: "network".into(),
        },
    )?;

    let attention: Vec<(AttentionKind, String, String, String)> = store
        .attention(&OWN)?
        .into_iter()
        .map(|item| (item.kind, item.title, item.artist, item.reason))
        .collect();
    assert_eq!(
        attention,
        [
            (
                AttentionKind::Held,
                "Song a".into(),
                "Artist".into(),
                "no result matched".into()
            ),
            (
                AttentionKind::Failed,
                "Song b".into(),
                "Artist".into(),
                "network".into()
            ),
        ]
    );
    assert_eq!(store.state(&OWN)?.sources.counts.failed, 1);

    list(&store, &OWN, &liked(), &[song("a"), song("b")])?;
    let sources = store.state(&OWN)?.sources;
    assert_eq!((sources.counts.failed, sources.counts.queued), (0, 1));
    assert_eq!(store.attention(&OWN)?.len(), 1);
    Ok(())
}

fn link_song(url: &str) -> WantedSong {
    WantedSong {
        source: SongSource::Link {
            item_url: url.into(),
            video_id: String::new(),
            direct: false,
        },
        ..song("x")
    }
}

#[test]
fn deciding_a_held_song_makes_it_wanted_with_that_route_and_later_changes_nothing() -> TestResult {
    let store = Store::open_in_memory()?;
    let mut d = link_song("https://example.test/d");
    d.title = "Song d".into();
    list(
        &store,
        &OWN,
        &liked(),
        &[song("a"), song("b"), song("c"), d],
    )?;
    for claimed in store.claim(Stage::Download, 4)? {
        store.settle_download(
            &claimed.id,
            &DownloadOutcome::Held {
                candidates: vec![candidate("v1")],
                reason: "no result matched".into(),
            },
        )?;
    }
    store.set_ticks(&OWN, &[])?;
    let held = store.held(&OWN, None)?;
    let id_of = |title: &str| -> Result<SongId, String> {
        held.iter()
            .find(|held| held.song.title == title)
            .map(|held| held.id.clone())
            .ok_or_else(|| format!("{title} is not held"))
    };
    store.decide(&id_of("Song a")?, &ReviewChoice::Candidate(candidate("v1")))?;
    store.decide(
        &id_of("Song b")?,
        &ReviewChoice::PastedLink("https://example.test/b".into()),
    )?;
    store.decide(&id_of("Song c")?, &ReviewChoice::Later)?;
    store.decide(&id_of("Song d")?, &ReviewChoice::OwnAudio)?;

    let routes: Vec<(String, Route)> = store
        .claim(Stage::Download, 10)?
        .into_iter()
        .map(|claimed| (claimed.song.title, claimed.route))
        .collect();
    assert_eq!(
        routes,
        [
            (
                "Song a".into(),
                Route::Link {
                    url: "https://music.youtube.com/watch?v=v1".into()
                }
            ),
            (
                "Song b".into(),
                Route::Link {
                    url: "https://example.test/b".into()
                }
            ),
            (
                "Song d".into(),
                Route::LinkAudio {
                    url: "https://example.test/d".into()
                }
            ),
        ]
    );
    let still_held: Vec<String> = store
        .held(&OWN, None)?
        .into_iter()
        .map(|held| held.song.title)
        .collect();
    assert_eq!(still_held, ["Song c"]);
    Ok(())
}

#[test]
fn deciding_never_removes_the_song_and_refuses_its_keys_in_that_library_only() -> TestResult {
    let store = Store::open_in_memory()?;
    let mut shouted = song("b");
    shouted.title = "SONG A".into();
    list(&store, &OWN, &liked(), &[song("a"), shouted.clone()])?;
    let claimed = store.claim(Stage::Download, 1)?;
    let id = &claimed.first().ok_or("nothing claimed")?.id;
    store.settle_download(
        id,
        &DownloadOutcome::Held {
            candidates: Vec::new(),
            reason: "no result matched".into(),
        },
    )?;
    store.decide(id, &ReviewChoice::Never)?;

    let state = store.state(&OWN)?;
    assert_eq!(state.sources.total(), 0, "the song left the store");
    assert!(nothing(&store.held(&OWN, None)?));

    list(&store, &OWN, &liked(), &[shouted.clone()])?;
    assert_eq!(
        store.state(&OWN)?.sources.total(),
        0,
        "its other key is never too"
    );

    let sam = LibraryId::Other("Sam".into());
    list(&store, &sam, &liked(), &[shouted])?;
    assert_eq!(
        store.state(&sam)?.sources.total(),
        1,
        "Sam's library still takes it"
    );
    Ok(())
}

/// Lists `titles` in Liked Songs and lands every one of them.
fn land_all(store: &Store, keys: &[&str]) -> Result<(), Box<dyn std::error::Error>> {
    let songs: Vec<WantedSong> = keys.iter().map(|key| song(key)).collect();
    list(store, &OWN, &liked(), &songs)?;
    for claimed in store.claim(Stage::Download, keys.len())? {
        store.settle_download(
            &claimed.id,
            &DownloadOutcome::Landed {
                path: format!("/music/Artist/Album/{}.opus", claimed.song.title).into(),
                format: Format::Opus,
                has_cover: true,
            },
        )?;
    }
    Ok(())
}

#[test]
fn the_genre_stage_gets_waiting_songs_oldest_first_and_settling_sets_the_genre_state() -> TestResult
{
    let store = Store::open_in_memory()?;
    land_all(&store, &["a", "b", "c"])?;

    let first = store.claim(Stage::Genre, 2)?;
    let titles: Vec<&str> = first
        .iter()
        .map(|claimed| claimed.song.title.as_str())
        .collect();
    assert_eq!(titles, ["Song a", "Song b"]);
    assert_eq!(
        store.state(&OWN)?.library.in_hand.map(|song| song.title),
        Some("Song a".to_owned())
    );
    let [a, b] = &first[..] else {
        return Err("expected two claims".into());
    };
    store.settle_genre(&a.id, GenreOutcome::Found)?;
    store.settle_genre(&b.id, GenreOutcome::NoneFound)?;
    let genres = store.state(&OWN)?.library.genres;
    assert_eq!((genres.has, genres.none_found, genres.waiting), (1, 1, 1));
    assert!(store.state(&OWN)?.library.in_hand.is_none());

    let next = store.claim(Stage::Genre, 5)?;
    let titles: Vec<&str> = next
        .iter()
        .map(|claimed| claimed.song.title.as_str())
        .collect();
    assert_eq!(
        titles,
        ["Song c"],
        "none found is not asked again by itself"
    );

    store.ask_for_genres_again(&OWN)?;
    let genres = store.state(&OWN)?.library.genres;
    assert_eq!((genres.has, genres.none_found, genres.waiting), (1, 0, 2));
    let again = store.claim(Stage::Genre, 5)?;
    let titles: Vec<&str> = again
        .iter()
        .map(|claimed| claimed.song.title.as_str())
        .collect();
    assert_eq!(titles, ["Song b"], "c is still in hand");
    Ok(())
}

#[test]
fn a_song_whose_file_is_gone_is_wanted_again_if_a_source_names_it_and_leaves_otherwise()
-> TestResult {
    let store = Store::open_in_memory()?;
    land_all(&store, &["a", "b"])?;
    list(&store, &OWN, &liked(), &[song("a")])?;
    let both = store.claim(Stage::Genre, 2)?;
    for claimed in &both {
        store.settle_genre(&claimed.id, GenreOutcome::FileGone)?;
    }

    let state = store.state(&OWN)?;
    assert_eq!(state.library.total(), 0, "neither has a file now");
    assert_eq!(state.sources.counts.queued, 1, "a is named by Liked Songs");
    let titles: Vec<String> = store
        .claim(Stage::Download, 5)?
        .into_iter()
        .map(|claimed| claimed.song.title)
        .collect();
    assert_eq!(titles, ["Song a"]);
    Ok(())
}
