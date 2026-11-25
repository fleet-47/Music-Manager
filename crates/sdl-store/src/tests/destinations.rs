//! Destinations: what is remembered and what each holds (F14).

use std::path::Path;

use sdl_core::{Destination, DestinationChoice, Format, Selection, SongId};

use super::reconcile::{seen, tags};
use super::{OWN, TestResult, list, playlist, song};
use crate::{Holds, SongSelection, Store};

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
    store.remember_destination(&destination, &choice, Some(&OWN))?;

    let everything = store.select(&OWN, &SongSelection::Whole)?;
    let a: SongId = everything.first().ok_or("no songs")?.id.clone();
    store.record_holds(
        &destination.id,
        std::slice::from_ref(&a),
        2_000,
        Holds::Scanned,
    )?;

    let state = store.state(&OWN)?;
    let [line] = &state.destinations.lines[..] else {
        return Err("expected one destination line".into());
    };
    assert_eq!(line.destination, destination);
    assert_eq!(line.format, Some(Format::Mp3));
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
    store.record_holds(&destination.id, &both, 3_000, Holds::Synced)?;
    let line = &store.state(&OWN)?.destinations.lines[0];
    assert_eq!(
        (line.songs_there, line.last_sync, line.last_scan),
        (2, Some(3_000), Some(3_000))
    );
    Ok(())
}
