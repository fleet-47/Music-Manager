//! Claiming, releasing and settling songs for the stages (F14).

use std::path::Path;
use std::time::Duration;

use sdl_core::{
    AttentionKind, Candidate, Destination, DestinationChoice, DownloadOutcome, Format,
    GenreOutcome, LibraryId, ReviewChoice, Route, SongId, SongSource, SourceId, Stage, WantedSong,
};

use super::reconcile::{seen, tags};
use super::{NOW, OWN, TestResult, liked, list, list_routed, nothing, playlist, song};
use crate::{Holds, SeenFile, Session, SongSelection, Store};

#[test]
fn the_download_stage_is_given_the_oldest_wanted_songs_of_ticked_sources_once() -> TestResult {
    let store = Store::open_in_memory()?;
    store.set_session(Session::LibrariesFound(vec![OWN]))?;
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
        .state(&OWN, NOW)?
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
    store.set_session(Session::LibrariesFound(vec![OWN]))?;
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
        NOW,
    )?;

    let state = store.state(&OWN, NOW)?;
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
    store.set_session(Session::LibrariesFound(vec![OWN]))?;
    list(&store, &OWN, &liked(), &[song("a"), song("b")])?;
    for claimed in store.claim(Stage::Download, 1)? {
        store.settle_download(
            &claimed.id,
            &DownloadOutcome::Landed {
                path: "/music/Artist/Album/Song a.opus".into(),
                format: Format::Opus,
                has_cover: false,
            },
            NOW,
        )?;
    }
    list(&store, &OWN, &liked(), &[])?;

    let state = store.state(&OWN, NOW)?;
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
    store.set_session(Session::LibrariesFound(vec![OWN]))?;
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
        NOW,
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

    let sources = store.state(&OWN, NOW)?.sources;
    assert_eq!(sources.counts.held, 1);
    let held_per_line: Vec<u64> = sources.lines.iter().map(|line| line.counts.held).collect();
    assert_eq!(held_per_line, [1, 1]);
    Ok(())
}

#[test]
fn a_failed_download_keeps_its_reason_and_a_later_page_makes_it_wanted_again() -> TestResult {
    let store = Store::open_in_memory()?;
    store.set_session(Session::LibrariesFound(vec![OWN]))?;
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
        NOW,
    )?;
    store.settle_download(
        &b.id,
        &DownloadOutcome::Failed {
            reason: "network".into(),
        },
        NOW,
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
    assert_eq!(store.state(&OWN, NOW)?.sources.counts.failed, 1);

    list(&store, &OWN, &liked(), &[song("a"), song("b")])?;
    let sources = store.state(&OWN, NOW)?.sources;
    assert_eq!((sources.counts.failed, sources.counts.queued), (0, 1));
    assert_eq!(store.attention(&OWN)?.len(), 1);
    Ok(())
}

fn link_song(url: &str) -> WantedSong {
    WantedSong {
        source: SongSource::Link {
            item_url: url.into(),
            video_id: String::new(),
        },
        ..song("x")
    }
}

#[test]
fn deciding_a_held_song_makes_it_wanted_with_that_route_and_later_changes_nothing() -> TestResult {
    let store = Store::open_in_memory()?;
    store.set_session(Session::LibrariesFound(vec![OWN]))?;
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
            NOW,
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
    store.set_session(Session::LibrariesFound(vec![OWN]))?;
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
        NOW,
    )?;
    store.decide(id, &ReviewChoice::Never)?;

    let state = store.state(&OWN, NOW)?;
    assert_eq!(state.sources.total(), 0, "the song left the store");
    assert!(nothing(&store.held(&OWN, None)?));

    list(&store, &OWN, &liked(), &[shouted.clone()])?;
    assert_eq!(
        store.state(&OWN, NOW)?.sources.total(),
        0,
        "its other key is never too"
    );

    let sam = LibraryId::Other("Sam".into());
    list(&store, &sam, &liked(), &[shouted])?;
    assert_eq!(
        store.state(&sam, NOW)?.sources.total(),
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
            NOW,
        )?;
    }
    Ok(())
}

#[test]
fn a_genre_claim_gives_each_downloaded_song_with_its_file() -> TestResult {
    let store = Store::open_in_memory()?;
    store.set_session(Session::LibrariesFound(vec![OWN]))?;
    land_all(&store, &["a", "b"])?;

    let claimed = store.claim_genres(5)?;
    let found: Vec<(&str, &Path)> = claimed
        .iter()
        .map(|claim| (claim.claimed.song.title.as_str(), claim.file.as_path()))
        .collect();
    assert_eq!(
        found,
        [
            ("Song a", Path::new("/music/Artist/Album/Song a.opus")),
            ("Song b", Path::new("/music/Artist/Album/Song b.opus")),
        ]
    );
    assert!(nothing(&store.claim(Stage::Genre, 5)?), "both are in hand");
    Ok(())
}

#[test]
fn the_genre_stage_gets_waiting_songs_oldest_first_and_settling_sets_the_genre_state() -> TestResult
{
    let store = Store::open_in_memory()?;
    store.set_session(Session::LibrariesFound(vec![OWN]))?;
    land_all(&store, &["a", "b", "c"])?;

    let first = store.claim(Stage::Genre, 2)?;
    let titles: Vec<&str> = first
        .iter()
        .map(|claimed| claimed.song.title.as_str())
        .collect();
    assert_eq!(titles, ["Song a", "Song b"]);
    assert_eq!(
        store
            .state(&OWN, NOW)?
            .library
            .in_hand
            .map(|song| song.title),
        Some("Song a".to_owned())
    );
    let [a, b] = &first[..] else {
        return Err("expected two claims".into());
    };
    store.settle_genre(&a.id, GenreOutcome::Found, NOW)?;
    store.settle_genre(&b.id, GenreOutcome::NoneFound, NOW)?;
    let genres = store.state(&OWN, NOW)?.library.genres;
    assert_eq!((genres.has, genres.none_found, genres.waiting), (1, 1, 1));
    assert!(store.state(&OWN, NOW)?.library.in_hand.is_none());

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
    let genres = store.state(&OWN, NOW)?.library.genres;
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
    store.set_session(Session::LibrariesFound(vec![OWN]))?;
    land_all(&store, &["a", "b"])?;
    list(&store, &OWN, &liked(), &[song("a")])?;
    let both = store.claim(Stage::Genre, 2)?;
    for claimed in &both {
        store.settle_genre(&claimed.id, GenreOutcome::FileGone, NOW)?;
    }

    let state = store.state(&OWN, NOW)?;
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

#[test]
fn a_page_entrys_route_is_kept_with_its_song_and_claim_hands_it_back_unchanged() -> TestResult {
    let store = Store::open_in_memory()?;
    store.set_session(Session::LibrariesFound(vec![OWN]))?;
    let link = Route::Link {
        url: "https://music.youtube.com/watch?v=abc".into(),
    };
    let file = Route::File {
        path: "/Volumes/SNOWSKY/Music/A/Al/one.mp3".into(),
    };
    list_routed(
        &store,
        &OWN,
        &liked(),
        &[
            (song("a"), Route::Search),
            (song("b"), link.clone()),
            (song("c"), file.clone()),
        ],
    )?;
    let routes: Vec<Route> = store
        .claim(Stage::Download, 5)?
        .into_iter()
        .map(|claimed| claimed.route)
        .collect();
    assert_eq!(routes, [Route::Search, link, file]);
    Ok(())
}

#[test]
fn a_review_decision_replaces_the_route_the_entry_gave() -> TestResult {
    let store = Store::open_in_memory()?;
    store.set_session(Session::LibrariesFound(vec![OWN]))?;
    let given = Route::Link {
        url: "https://music.youtube.com/watch?v=abc".into(),
    };
    list_routed(&store, &OWN, &liked(), &[(song("a"), given)])?;
    let claimed = store.claim(Stage::Download, 1)?;
    let id = claimed.first().ok_or("nothing claimed")?.id.clone();
    store.settle_download(
        &id,
        &DownloadOutcome::Held {
            candidates: vec![candidate("v1")],
            reason: "no result matched".into(),
        },
        NOW,
    )?;
    store.decide(&id, &ReviewChoice::Candidate(candidate("v1")))?;

    let routes: Vec<Route> = store
        .claim(Stage::Download, 5)?
        .into_iter()
        .map(|claimed| claimed.route)
        .collect();
    assert_eq!(
        routes,
        [Route::Link {
            url: "https://music.youtube.com/watch?v=v1".into()
        }]
    );
    Ok(())
}

#[test]
fn a_wanted_song_listed_again_with_another_route_takes_the_new_one() -> TestResult {
    let store = Store::open_in_memory()?;
    store.set_session(Session::LibrariesFound(vec![OWN]))?;
    list_routed(&store, &OWN, &liked(), &[(song("a"), Route::Search)])?;
    let again = Route::File {
        path: "/Volumes/X/a.mp3".into(),
    };
    list_routed(&store, &OWN, &liked(), &[(song("a"), again.clone())])?;

    let routes: Vec<Route> = store
        .claim(Stage::Download, 5)?
        .into_iter()
        .map(|claimed| claimed.route)
        .collect();
    assert_eq!(routes, [again]);
    Ok(())
}

#[test]
fn the_state_counts_the_downloads_landed_in_each_of_the_last_thirty_minutes() -> TestResult {
    let store = Store::open_in_memory()?;
    store.set_session(Session::LibrariesFound(vec![OWN]))?;
    assert!(
        store
            .state(&OWN, 10_000)?
            .sources
            .finished
            .per_minute
            .is_empty(),
        "nothing finished yet"
    );
    list(&store, &OWN, &liked(), &[song("a"), song("b"), song("c")])?;
    let landed = |name: &str| DownloadOutcome::Landed {
        path: format!("/music/Me/Artist/Album/{name}.opus").into(),
        format: Format::Opus,
        has_cover: true,
    };
    // Worked by hand with now = 10 000: 30 s ago and 90 s ago are the last two minutes,
    // 400 s ago is the seventh.
    for (claimed, ago, name) in store
        .claim(Stage::Download, 3)?
        .iter()
        .zip([30, 90, 400])
        .zip(["a", "b", "c"])
        .map(|((claimed, ago), name)| (claimed, ago, name))
    {
        store.settle_download(&claimed.id, &landed(name), 10_000 - ago)?;
    }

    let finished = store.state(&OWN, 10_000)?.sources.finished;
    assert_eq!(finished.per_minute.len(), 30);
    assert_eq!(finished.in_last_five_minutes(), 2);
    assert_eq!(
        finished.per_minute[29], 1,
        "30 s ago is the minute just gone"
    );
    assert_eq!(
        finished.per_minute[23], 1,
        "400 s ago is the seventh minute back"
    );
    Ok(())
}

#[test]
fn genres_found_and_files_written_are_counted_and_nothing_else_is() -> TestResult {
    let store = Store::open_in_memory()?;
    store.set_session(Session::LibrariesFound(vec![OWN]))?;
    store.reconcile(
        &OWN,
        Path::new("/music/Me"),
        &[
            seen("Artist/Album/Song a.opus", 10, 5, tags("Song a")),
            seen("Artist/Album/Song b.opus", 10, 5, tags("Song b")),
        ],
    )?;
    let destination = Destination::folder(Path::new("/out/phone"));
    store.remember_destination(&destination, &DestinationChoice::default(), None, None)?;
    let songs: Vec<SongId> = store
        .select(&OWN, &SongSelection::Whole)?
        .into_iter()
        .map(|song| song.id)
        .collect();
    store.record_holds(&destination.id, &OWN, &songs, &[], 9_990, Holds::Synced)?;
    let state = store.state(&OWN, 10_000)?;
    assert!(state.sources.finished.per_minute.is_empty());
    assert!(state.library.finished.per_minute.is_empty());
    assert!(state.destinations.finished.per_minute.is_empty());

    let claimed = store.claim(Stage::Genre, 2)?;
    let [found, none] = &claimed[..] else {
        return Err("expected two genre claims".into());
    };
    store.settle_genre(&found.id, GenreOutcome::Found, 9_970)?;
    store.settle_genre(&none.id, GenreOutcome::NoneFound, 9_980)?;
    store.note_written(&destination.id, 9_995)?;

    let state = store.state(&OWN, 10_000)?;
    assert_eq!(state.library.finished.in_last_five_minutes(), 1);
    assert_eq!(state.destinations.finished.in_last_five_minutes(), 1);
    assert!(state.sources.finished.per_minute.is_empty());
    Ok(())
}

#[test]
fn asking_for_genres_again_makes_only_that_librarys_none_found_songs_wait() -> TestResult {
    let store = Store::open_in_memory()?;
    store.set_session(Session::LibrariesFound(vec![
        OWN,
        LibraryId::Other("Sam".into()),
    ]))?;
    let sam = LibraryId::Other("Sam".into());
    store.reconcile(
        &OWN,
        Path::new("/music/Me"),
        &[seen("Artist/Album/Song a.opus", 10, 5, tags("Song a"))],
    )?;
    store.reconcile(
        &sam,
        Path::new("/music/Sam"),
        &[SeenFile {
            path: "/music/Sam/Artist/Album/Song c.opus".into(),
            ..seen("unused.opus", 10, 5, tags("Song c"))
        }],
    )?;
    for claimed in store.claim(Stage::Genre, 5)? {
        store.settle_genre(&claimed.id, GenreOutcome::NoneFound, NOW)?;
    }
    assert_eq!(store.state(&OWN, NOW)?.library.genres.none_found, 1);

    store.ask_for_genres_again(&OWN)?;

    let genres = store.state(&OWN, NOW)?.library.genres;
    assert_eq!((genres.waiting, genres.none_found), (1, 0));
    let genres = store.state(&sam, NOW)?.library.genres;
    assert_eq!((genres.waiting, genres.none_found), (0, 1));
    Ok(())
}

#[test]
fn a_song_decided_in_review_keeps_its_decisions_route_when_its_source_lists_it_again() -> TestResult
{
    let store = Store::open_in_memory()?;
    store.set_session(Session::LibrariesFound(vec![OWN]))?;
    list_routed(&store, &OWN, &liked(), &[(song("a"), Route::Search)])?;
    let claimed = store.claim(Stage::Download, 1)?;
    let id = claimed.first().ok_or("nothing claimed")?.id.clone();
    store.settle_download(
        &id,
        &DownloadOutcome::Held {
            candidates: vec![candidate("v1")],
            reason: "no result matched".into(),
        },
        NOW,
    )?;
    store.decide(&id, &ReviewChoice::Candidate(candidate("v1")))?;
    list_routed(&store, &OWN, &liked(), &[(song("a"), Route::Search)])?;

    let routes: Vec<Route> = store
        .claim(Stage::Download, 5)?
        .into_iter()
        .map(|claimed| claimed.route)
        .collect();
    assert_eq!(
        routes,
        [Route::Link {
            url: "https://music.youtube.com/watch?v=v1".into()
        }]
    );
    Ok(())
}

#[test]
fn the_download_stage_is_given_no_song_of_a_library_not_marked_found() -> TestResult {
    let store = Store::open_in_memory()?;
    let ana = LibraryId::Other("Ana".into());
    list(&store, &OWN, &liked(), &[song("a")])?;
    list(&store, &ana, &liked(), &[song("b")])?;
    store.set_ticks(&OWN, &[liked()])?;
    store.set_ticks(&ana, &[liked()])?;
    store.set_session(Session::LibrariesFound(vec![OWN]))?;

    let titles = |claimed: Vec<sdl_core::Claimed>| -> Vec<String> {
        claimed
            .into_iter()
            .map(|claimed| claimed.song.title)
            .collect()
    };
    assert_eq!(titles(store.claim(Stage::Download, 5)?), ["Song a"]);

    store.set_session(Session::LibrariesFound(vec![OWN, ana]))?;
    assert_eq!(titles(store.claim(Stage::Download, 5)?), ["Song b"]);
    Ok(())
}

#[test]
fn the_genre_stage_is_given_no_song_of_a_library_not_marked_found_and_its_row_is_unchanged()
-> TestResult {
    let store = Store::open_in_memory()?;
    let ana = LibraryId::Other("Ana".into());
    store.set_session(Session::LibrariesFound(vec![OWN, ana.clone()]))?;
    list(&store, &ana, &liked(), &[song("b")])?;
    store.set_ticks(&ana, &[liked()])?;
    let claimed = store.claim(Stage::Download, 5)?;
    let id = claimed.first().ok_or("nothing claimed")?.id.clone();
    store.settle_download(
        &id,
        &DownloadOutcome::Landed {
            path: "/music/Ana/Artist/Album/Song b.opus".into(),
            format: Format::Opus,
            has_cover: true,
        },
        NOW,
    )?;
    store.set_session(Session::LibrariesFound(vec![OWN]))?;

    assert!(nothing(&store.claim(Stage::Genre, 5)?));
    let state = store.state(&ana, NOW)?.library;
    assert_eq!(state.genres.waiting, 1);
    assert!(state.in_hand.is_none());

    store.set_session(Session::LibrariesFound(vec![OWN, ana]))?;
    assert_eq!(store.claim(Stage::Genre, 5)?.len(), 1);
    Ok(())
}

#[test]
fn a_decided_song_whose_download_failed_keeps_its_decisions_route_when_listed_again() -> TestResult
{
    let store = Store::open_in_memory()?;
    store.set_session(Session::LibrariesFound(vec![OWN]))?;
    list_routed(&store, &OWN, &liked(), &[(song("a"), Route::Search)])?;
    let id = store
        .claim(Stage::Download, 1)?
        .first()
        .ok_or("nothing claimed")?
        .id
        .clone();
    store.settle_download(
        &id,
        &DownloadOutcome::Held {
            candidates: vec![candidate("v1")],
            reason: "no result matched".into(),
        },
        NOW,
    )?;
    store.decide(&id, &ReviewChoice::Candidate(candidate("v1")))?;
    assert_eq!(store.claim(Stage::Download, 1)?.len(), 1);
    store.settle_download(
        &id,
        &DownloadOutcome::Failed {
            reason: "the video is gone".into(),
        },
        NOW,
    )?;
    // Listed again, the failed song is wanted again and still goes by the decision.
    list_routed(&store, &OWN, &liked(), &[(song("a"), Route::Search)])?;

    let routes: Vec<Route> = store
        .claim(Stage::Download, 5)?
        .into_iter()
        .map(|claimed| claimed.route)
        .collect();
    assert_eq!(
        routes,
        [Route::Link {
            url: "https://music.youtube.com/watch?v=v1".into()
        }]
    );
    Ok(())
}

#[test]
fn held_songs_tried_again_are_wanted_with_their_route_and_songs_of_other_libraries_stay_held()
-> TestResult {
    let store = Store::open_in_memory()?;
    let sam = LibraryId::Other("Sam".into());
    store.set_session(Session::LibrariesFound(vec![OWN, sam.clone()]))?;
    list(&store, &OWN, &liked(), &[song("a"), song("b")])?;
    list(&store, &sam, &liked(), &[song("c")])?;
    store.set_ticks(&OWN, &[liked()])?;
    store.set_ticks(&sam, &[liked()])?;
    for claimed in store.claim(Stage::Download, 3)? {
        if claimed.song.title == "Song b" {
            store.release(&claimed.id)?;
        } else {
            store.settle_download(
                &claimed.id,
                &DownloadOutcome::Held {
                    candidates: vec![candidate("v1")],
                    reason: "no result matched".into(),
                },
                NOW,
            )?;
        }
    }
    assert_eq!(store.held(&OWN, None)?.len(), 1);

    store.try_held_again(&OWN)?;

    assert_eq!(store.held(&OWN, None)?.len(), 0);
    assert_eq!(store.held(&sam, None)?.len(), 1);
    assert_eq!(store.state(&OWN, NOW)?.sources.counts.queued, 2);
    let again = store.claim(Stage::Download, 3)?;
    let mut titles: Vec<&str> = again
        .iter()
        .map(|claimed| claimed.song.title.as_str())
        .collect();
    titles.sort_unstable();
    assert_eq!(titles, ["Song a", "Song b"]);
    assert!(again.iter().all(|claimed| claimed.route == Route::Search));
    Ok(())
}
