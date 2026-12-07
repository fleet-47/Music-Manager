//! Destinations: what is remembered and what each holds (F14).

use std::path::Path;

use sdl_core::{Destination, DestinationChoice, Device, Format, LibraryId, Selection, SongId};

use super::reconcile::{seen, tags};
use super::{NOW, OWN, TestResult, list, playlist, song};
use crate::{DiskSpace, Holds, SeenFile, Session, SongSelection, Store};

#[test]
fn a_remembered_destination_shows_what_its_selection_names_and_what_it_holds() -> TestResult {
    let store = Store::open_in_memory()?;
    list(
        &store,
        &OWN,
        &playlist("mix", "Mix"),
        &[song("a"), song("b"), song("c")],
    )?;
    list(&store, &OWN, &playlist("other", "Other"), &[song("d")])?;
    store.reconcile(
        &OWN,
        Path::new("/music/Me"),
        &[
            seen("Artist/Album/Song a.opus", 10, 5, tags("Song a")),
            seen("Artist/Album/Song b.opus", 10, 5, tags("Song b")),
            seen("Artist/Album/Song c.opus", 10, 5, tags("Song c")),
            seen("Artist/Album/Song d.opus", 10, 5, tags("Song d")),
        ],
    )?;
    let destination = Destination::folder(Path::new("/out/phone"));
    let choice = DestinationChoice {
        what: Selection {
            whole_library: false,
            playlists: vec!["Mix".into()],
        },
        format: Some(Format::Mp3),
        ..DestinationChoice::default()
    };
    store.remember_destination(&destination, &choice, Some(&OWN), None)?;

    let everything = store.select(&OWN, &SongSelection::Whole)?;
    let a: SongId = everything.first().ok_or("no songs")?.id.clone();
    store.record_holds(
        &destination.id,
        &OWN,
        std::slice::from_ref(&a),
        &[],
        2_000,
        Holds::Scanned,
    )?;

    let state = store.state(&OWN, NOW)?;
    let [line] = &state.destinations.lines[..] else {
        return Err("expected one destination line".into());
    };
    assert_eq!(line.destination, destination);
    assert_eq!(line.choice.format, Some(Format::Mp3));
    assert_eq!(
        (line.songs_in_selection, line.songs_there, line.to_copy()),
        (3, 1, 2)
    );
    assert_eq!((line.last_scan, line.last_sync), (Some(2_000), None));
    assert!(!line.plugged_in);

    let both: Vec<SongId> = everything
        .iter()
        .take(2)
        .map(|song| song.id.clone())
        .collect();
    store.record_holds(&destination.id, &OWN, &both, &[], 3_000, Holds::Synced)?;
    let line = &store.state(&OWN, NOW)?.destinations.lines[0];
    assert_eq!(
        (line.songs_there, line.last_sync, line.last_scan),
        (2, Some(3_000), Some(3_000))
    );
    Ok(())
}

#[test]
fn recording_what_a_destination_holds_replaces_only_that_librarys_songs() -> TestResult {
    let store = Store::open_in_memory()?;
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
    let destination = Destination::folder(Path::new("/out/phone"));
    store.remember_destination(
        &destination,
        &DestinationChoice::default(),
        Some(&OWN),
        None,
    )?;
    let mine = store.select(&OWN, &SongSelection::Whole)?;
    let theirs = store.select(&sam, &SongSelection::Whole)?;
    let mine: Vec<SongId> = mine.into_iter().map(|song| song.id).collect();
    let theirs: Vec<SongId> = theirs.into_iter().map(|song| song.id).collect();

    store.record_holds(&destination.id, &OWN, &mine, &[], 2_000, Holds::Synced)?;
    store.record_holds(&destination.id, &sam, &theirs, &[], 3_000, Holds::Scanned)?;

    assert_eq!(store.state(&OWN, NOW)?.destinations.lines[0].songs_there, 1);
    assert_eq!(store.state(&sam, NOW)?.destinations.lines[0].songs_there, 1);
    Ok(())
}

#[test]
fn a_destinations_line_carries_its_remembered_choices_and_names_another_library_last_synced()
-> TestResult {
    let store = Store::open_in_memory()?;
    let sam = LibraryId::Other("Sam".into());
    store.save_library(&OWN, "Me")?;
    store.save_library(&sam, "Sam")?;
    let phone = Destination::folder(Path::new("/out/phone"));
    let fresh = Destination::folder(Path::new("/out/fresh"));
    let choice = DestinationChoice {
        format: Some(Format::M4a),
        keep_cover: false,
        ..DestinationChoice::default()
    };
    store.remember_destination(&phone, &choice, Some(&sam), None)?;
    store.remember_destination(&fresh, &DestinationChoice::default(), None, None)?;

    let lines = store.state(&OWN, NOW)?.destinations.lines;
    let [phone_line, fresh_line] = &lines[..] else {
        return Err("expected two lines".into());
    };
    assert_eq!(phone_line.choice, choice);
    assert_eq!(phone_line.other_library.as_deref(), Some("Sam"));
    assert_eq!(fresh_line.choice, DestinationChoice::default());
    assert_eq!(fresh_line.other_library, None);

    let lines = store.state(&sam, NOW)?.destinations.lines;
    assert_eq!(lines[0].other_library, None, "Sam is the library read for");
    Ok(())
}

#[test]
fn a_remembered_destination_shows_its_recorded_space_until_the_player_is_seen() -> TestResult {
    let store = Store::open_in_memory()?;
    let device = Device {
        name: "SNOWSKY".into(),
        mount_point: "/Volumes/SNOWSKY".into(),
        volume_uuid: Some("UUID-1".into()),
        free_bytes: 100,
        size_bytes: Some(900),
        disk_image: false,
        not_mounted: None,
    };
    let destination = Destination::player(&device);
    store.remember_destination(
        &destination,
        &DestinationChoice::default(),
        None,
        Some(DiskSpace {
            free_bytes: Some(500),
            size_bytes: Some(1_000),
        }),
    )?;

    let line = store.state(&OWN, NOW)?.destinations.lines[0].clone();
    assert_eq!((line.free_bytes, line.size_bytes), (Some(500), Some(1_000)));
    assert!(!line.plugged_in);

    store.set_session(Session::Players(vec![device]))?;
    let line = store.state(&OWN, NOW)?.destinations.lines[0].clone();
    assert_eq!((line.free_bytes, line.size_bytes), (Some(100), Some(900)));
    assert!(line.plugged_in);
    Ok(())
}

#[test]
fn recording_a_sync_changes_only_the_songs_it_looked_for() -> TestResult {
    let store = Store::open_in_memory()?;
    let sam = LibraryId::Other("Sam".into());
    store.reconcile(
        &OWN,
        Path::new("/music/Me"),
        &[
            seen("Artist/Album/Song a.opus", 10, 5, tags("Song a")),
            seen("Artist/Album/Song b.opus", 10, 5, tags("Song b")),
            seen("Artist/Album/Song c.opus", 10, 5, tags("Song c")),
        ],
    )?;
    store.reconcile(
        &sam,
        Path::new("/music/Sam"),
        &[SeenFile {
            path: "/music/Sam/Artist/Album/Song d.opus".into(),
            ..seen("unused.opus", 10, 5, tags("Song d"))
        }],
    )?;
    let destination = Destination::folder(Path::new("/out/phone"));
    store.remember_destination(
        &destination,
        &DestinationChoice::default(),
        Some(&OWN),
        None,
    )?;
    let ids = |library: &LibraryId| -> Result<Vec<SongId>, crate::StoreError> {
        Ok(store
            .select(library, &SongSelection::Whole)?
            .into_iter()
            .map(|song| song.id)
            .collect())
    };
    let mine = ids(&OWN)?;
    let [a, b, _c] = &mine[..] else {
        return Err("expected three songs".into());
    };
    let theirs = ids(&sam)?;
    let there = |library: &LibraryId| -> Result<u64, crate::StoreError> {
        Ok(store.state(library, NOW)?.destinations.lines[0].songs_there)
    };
    store.record_holds(&destination.id, &OWN, &mine, &[], 1_000, Holds::Synced)?;
    store.record_holds(&destination.id, &sam, &theirs, &[], 1_100, Holds::Synced)?;
    assert_eq!((there(&OWN)?, there(&sam)?), (3, 1));

    store.record_holds(
        &destination.id,
        &OWN,
        std::slice::from_ref(a),
        std::slice::from_ref(b),
        2_000,
        Holds::Synced,
    )?;
    assert_eq!((there(&OWN)?, there(&sam)?), (2, 1), "C stays, B is gone");

    store.record_holds(
        &destination.id,
        &OWN,
        &[],
        std::slice::from_ref(a),
        3_000,
        Holds::Scanned,
    )?;
    assert_eq!(
        there(&OWN)?,
        1,
        "only C is left, so A went when it was not found"
    );

    store.record_holds(&destination.id, &OWN, &[], &[], 4_000, Holds::Scanned)?;
    assert_eq!((there(&OWN)?, there(&sam)?), (1, 1));
    Ok(())
}
