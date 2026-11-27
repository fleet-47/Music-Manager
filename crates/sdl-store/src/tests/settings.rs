//! The chosen library and the libraries the store knows (F12, F14).

use std::path::Path;

use sdl_core::LibraryId;

use super::reconcile::{seen, tags};
use super::{NOW, OWN, TestResult};
use crate::{SeenFile, Session, Store};

#[test]
fn the_chosen_library_is_remembered_and_the_state_names_every_library_with_songs() -> TestResult {
    let folder = tempfile::tempdir()?;
    let path = folder.path().join("sdl.db");
    let sam = LibraryId::Other("Sam".into());
    let store = Store::open(&path)?;
    assert_eq!(
        store.chosen_library()?,
        LibraryId::Own,
        "the owner's own until another is chosen"
    );
    store.reconcile(
        &OWN,
        Path::new("/music/Me"),
        &[
            seen("Artist/Album/Song a.opus", 10, 5, tags("Song a")),
            seen("Artist/Album/Song b.opus", 10, 5, tags("Song b")),
        ],
    )?;
    store.reconcile(
        &sam,
        Path::new("/music/Sam"),
        &[SeenFile {
            path: "/music/Sam/Artist/Album/Song c.opus".into(),
            ..seen("unused.opus", 10, 5, tags("Song c"))
        }],
    )?;
    store.choose_library(&sam)?;
    drop(store);

    let reopened = Store::open(&path)?;
    assert_eq!(reopened.chosen_library()?, sam);
    let libraries: Vec<(LibraryId, String, u64)> = reopened
        .state(&sam, NOW)?
        .libraries
        .iter()
        .map(|library| (library.id.clone(), library.name.clone(), library.songs))
        .collect();
    assert_eq!(
        libraries,
        [
            (LibraryId::Own, "Me".to_owned(), 2),
            (sam, "Sam".to_owned(), 1)
        ]
    );
    Ok(())
}

#[test]
fn every_saved_library_is_listed_with_its_name_its_songs_and_whether_it_was_found() -> TestResult {
    let store = Store::open_in_memory()?;
    let sam = LibraryId::Other("Sam".into());
    let empty = LibraryId::Other("Empty".into());
    store.save_library(&OWN, "Me")?;
    store.save_library(&sam, "Sam")?;
    store.save_library(&empty, "Empty")?;
    store.reconcile(
        &OWN,
        Path::new("/music/Me"),
        &[seen("Artist/Album/Song a.opus", 10, 5, tags("Song a"))],
    )?;
    store.set_session(Session::LibrariesFound(vec![OWN, empty.clone()]))?;

    let libraries: Vec<(LibraryId, String, u64, bool)> = store
        .state(&OWN, NOW)?
        .libraries
        .iter()
        .map(|library| {
            (
                library.id.clone(),
                library.name.clone(),
                library.songs,
                library.reachable,
            )
        })
        .collect();
    assert_eq!(
        libraries,
        [
            (LibraryId::Own, "Me".to_owned(), 1, true),
            (empty, "Empty".to_owned(), 0, true),
            (sam, "Sam".to_owned(), 0, false),
        ]
    );
    Ok(())
}
