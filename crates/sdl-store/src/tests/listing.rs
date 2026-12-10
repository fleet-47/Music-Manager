//! Listing: begin, pages, finish (F14).

use rusqlite::Connection;

use sdl_core::{Entry, SourceKind, Stage};

use super::{NOW, OWN, TestResult, liked, links, list, page, playlist, song};
use crate::{Session, Store};

#[test]
fn a_store_opened_at_a_path_keeps_what_is_durable_and_uses_the_f14_settings() -> TestResult {
    let folder = tempfile::tempdir()?;
    let path = folder.path().join("sdl.db");
    let store = Store::open(&path)?;
    list(&store, &OWN, &liked(), &[song("a"), song("b"), song("c")])?;
    drop(store);

    let reopened = Store::open(&path)?;
    assert_eq!(reopened.state(&OWN, NOW)?.sources.total(), 3);

    let journal: String =
        Connection::open(&path)?.pragma_query_value(None, "journal_mode", |row| row.get(0))?;
    assert_eq!(journal, "wal");
    Ok(())
}

#[test]
fn a_listed_source_shows_its_songs_queued_and_one_line() -> TestResult {
    let store = Store::open_in_memory()?;
    let mut listing = store.begin_listing(&OWN, &liked())?;
    listing.add_page(&page(&[song("a"), song("b"), song("c")]))?;
    listing.finish(1_000)?;

    let sources = store.state(&OWN, NOW)?.sources;
    assert_eq!(sources.counts.queued, 3);
    assert_eq!(sources.total(), 3);
    let [line] = &sources.lines[..] else {
        return Err("expected one line".into());
    };
    assert_eq!(line.kind, SourceKind::Liked);
    assert_eq!(line.name, "Liked Songs");
    assert_eq!(line.counts.queued, 3);
    Ok(())
}

#[test]
fn a_page_counts_as_it_arrives_and_finishing_ends_the_listing_with_its_time() -> TestResult {
    let store = Store::open_in_memory()?;
    let mut listing = store.begin_listing(&OWN, &liked())?;
    listing.add_page(&page(&[song("a"), song("b")]))?;

    let during = store.state(&OWN, NOW)?.sources;
    assert_eq!(during.counts.queued, 2);
    assert!(during.lines.iter().all(|line| line.being_listed));
    assert_eq!(during.lines.first().map(|line| line.last_sync), Some(None));

    listing.finish(1_700_000_000)?;
    let after = store.state(&OWN, NOW)?.sources;
    let line = after.lines.first().ok_or("no line")?;
    assert!(!line.being_listed);
    assert_eq!(line.last_sync, Some(1_700_000_000));
    Ok(())
}

#[test]
fn a_song_named_by_two_sources_is_one_song_and_each_line_counts_it() -> TestResult {
    let store = Store::open_in_memory()?;
    list(&store, &OWN, &liked(), &[song("a"), song("b")])?;
    list(
        &store,
        &OWN,
        &playlist("pl", "Mix"),
        &[song("b"), song("c")],
    )?;

    let sources = store.state(&OWN, NOW)?.sources;
    assert_eq!(sources.total(), 3);
    let counts: Vec<u64> = sources
        .lines
        .iter()
        .map(|line| line.counts.queued)
        .collect();
    assert_eq!(counts, [2, 2]);
    Ok(())
}

#[test]
fn two_keys_at_the_same_place_with_letter_case_ignored_are_one_song() -> TestResult {
    let store = Store::open_in_memory()?;
    let mut shouted = song("b");
    shouted.title = "SONG A".into();
    shouted.artists = vec!["ARTIST".into()];
    shouted.album = Some("album".into());
    list(&store, &OWN, &liked(), &[song("a")])?;
    list(&store, &OWN, &playlist("pl", "Mix"), &[shouted])?;

    assert_eq!(store.state(&OWN, NOW)?.sources.total(), 1);
    Ok(())
}

#[test]
fn finishing_makes_the_sources_songs_exactly_what_the_pages_gave() -> TestResult {
    let store = Store::open_in_memory()?;
    list(&store, &OWN, &liked(), &[song("a"), song("b"), song("c")])?;
    list(&store, &OWN, &playlist("pl", "Mix"), &[song("c")])?;
    list(&store, &OWN, &liked(), &[song("a")])?;

    let sources = store.state(&OWN, NOW)?.sources;
    let counts: Vec<u64> = sources
        .lines
        .iter()
        .map(|line| line.counts.queued)
        .collect();
    assert_eq!(
        counts,
        [1, 1],
        "b is dropped from Liked Songs, c stays in Mix"
    );
    assert_eq!(sources.total(), 2);
    Ok(())
}

#[test]
fn a_listing_dropped_before_finish_keeps_its_pages_and_drops_nothing() -> TestResult {
    let store = Store::open_in_memory()?;
    list(&store, &OWN, &liked(), &[song("a"), song("b")])?;
    let mut listing = store.begin_listing(&OWN, &liked())?;
    listing.add_page(&page(&[song("c")]))?;
    drop(listing);

    let sources = store.state(&OWN, NOW)?.sources;
    let line = sources.lines.first().ok_or("no line")?;
    assert_eq!(line.counts.queued, 3, "a and b stay, c was added");
    assert!(!line.being_listed);
    Ok(())
}

#[test]
fn an_entry_given_only_as_a_key_keeps_its_song_in_the_source() -> TestResult {
    let store = Store::open_in_memory()?;
    list(&store, &OWN, &liked(), &[song("a"), song("b")])?;
    let mut listing = store.begin_listing(&OWN, &liked())?;
    let mut again = page(&[song("b")]);
    again.entries.insert(0, Entry::Delivered("a".into()));
    listing.add_page(&again)?;
    listing.finish(2_000)?;

    let sources = store.state(&OWN, NOW)?.sources;
    assert_eq!(
        sources.lines.first().map(|line| line.counts.queued),
        Some(2)
    );
    Ok(())
}

#[test]
fn finishing_a_collected_source_drops_nothing_so_its_songs_only_grow() -> TestResult {
    let store = Store::open_in_memory()?;
    store.set_session(Session::LibrariesFound(vec![OWN]))?;
    list(&store, &OWN, &links(), &[song("a")])?;
    list(&store, &OWN, &links(), &[song("b")])?;

    assert_eq!(store.delivered_keys(&OWN, &links().id)?, ["a", "b"]);
    let sources = store.state(&OWN, NOW)?.sources;
    assert_eq!(sources.counts.queued, 2);
    let claimed = store.claim(Stage::Download, 5)?;
    assert_eq!(claimed.len(), 2, "a is still wanted");
    Ok(())
}

#[test]
fn a_finish_whose_commit_fails_leaves_the_source_no_longer_being_listed() -> TestResult {
    let folder = tempfile::tempdir()?;
    let path = folder.path().join("sdl.db");
    let store = Store::open(&path)?;
    let mut listing = store.begin_listing(&OWN, &liked())?;
    listing.add_page(&page(&[song("a")]))?;
    assert!(store.state(&OWN, NOW)?.sources.lines[0].being_listed);

    // Makes the write finish does fail, from outside the store.
    Connection::open(&path)?.execute_batch(
        "CREATE TRIGGER refuse BEFORE UPDATE ON source
         BEGIN SELECT RAISE(ABORT, 'refused'); END;",
    )?;
    assert!(listing.finish(2_000).is_err());

    let line = &store.state(&OWN, NOW)?.sources.lines[0];
    assert!(!line.being_listed);
    assert_eq!(line.last_sync, None, "no time was saved");
    Ok(())
}

#[test]
fn a_listing_says_how_far_it_has_got_of_the_entries_the_source_said_it_has() -> TestResult {
    let store = Store::open_in_memory()?;
    let mut listing = store.begin_listing_of(&OWN, &liked(), Some(10))?;
    let line = |store: &Store| -> Result<Option<sdl_core::Listed>, Box<dyn std::error::Error>> {
        Ok(store
            .state(&OWN, NOW)?
            .sources
            .lines
            .first()
            .ok_or("no line")?
            .listed)
    };
    assert_eq!(
        line(&store)?,
        Some(sdl_core::Listed {
            entries: 0,
            of: Some(10)
        })
    );
    // Two songs and one entry that could not be read.
    let mut first = page(&[song("a"), song("b")]);
    first.unreadable = 1;
    listing.add_page(&first)?;
    assert_eq!(
        line(&store)?,
        Some(sdl_core::Listed {
            entries: 3,
            of: Some(10)
        })
    );
    listing.finish(1_000)?;
    assert_eq!(line(&store)?, None);
    // A source that says nothing of its size.
    let _listing = store.begin_listing(&OWN, &liked())?;
    assert_eq!(
        line(&store)?,
        Some(sdl_core::Listed {
            entries: 0,
            of: None
        })
    );
    Ok(())
}
