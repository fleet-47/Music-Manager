//! The chosen library and the libraries the store knows (F12, F14).

use std::path::Path;

use sdl_core::LibraryId;

use super::reconcile::{seen, tags};
use super::{OWN, TestResult};
use crate::{SeenFile, Store};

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
        .state(&sam)?
        .libraries
        .iter()
        .map(|library| (library.id.clone(), library.name.clone(), library.songs))
        .collect();
    assert_eq!(
        libraries,
        [
            (LibraryId::Own, String::new(), 2),
            (sam, "Sam".to_owned(), 1)
        ]
    );
    Ok(())
}
