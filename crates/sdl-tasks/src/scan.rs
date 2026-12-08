//! The library scan (F14): one library's files are walked and its rows brought in line with
//! them. Tags are read only for files that are new or changed, through one narrow seam, and a
//! scan told to stop writes nothing.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::UNIX_EPOCH;

use sdl_core::{Library, LibraryId, library_files};
use sdl_library::tags;
use sdl_store::{FileTags, SeenFile, Store, StoreError};

/// How the scan reads one file's tags; `None` when they cannot be read. Tests hold it to hold
/// the scan.
pub type ReadTags = Arc<dyn Fn(&Path) -> Option<FileTags> + Send + Sync>;

/// The tags of one library file as the scan reads them (F14): the real [`ReadTags`].
#[must_use]
pub fn read_tags(path: &Path) -> Option<FileTags> {
    tags::read(path).ok().map(|read| FileTags {
        song_id: read.song_id,
        title: read.title.unwrap_or_else(|| {
            path.file_stem()
                .map(|stem| stem.to_string_lossy().into_owned())
                .unwrap_or_default()
        }),
        artists: read.artists,
        album: read.album,
        has_genre: read.has_genre,
    })
}

/// Brings `library`'s rows (its ID is `id`) in line with its files. It blocks: it runs on a
/// blocking thread. When `stop` is set it returns at once without touching the store: a partial
/// list of the files seen would mark the unseen songs wanted or delete them.
///
/// # Errors
/// The store refused.
pub(crate) fn scan(
    store: &Store,
    library: &Library,
    id: &LibraryId,
    stop: &AtomicBool,
    read: &ReadTags,
) -> Result<(), StoreError> {
    let known: HashMap<PathBuf, (u64, u64)> = store
        .known_files(id)?
        .into_iter()
        .map(|file| (file.path, (file.size, file.modified)))
        .collect();
    let Ok(files) = library_files(library) else {
        return Ok(());
    };
    let mut seen = Vec::new();
    for path in files {
        if stop.load(Ordering::SeqCst) {
            return Ok(());
        }
        let Ok(meta) = std::fs::metadata(&path) else {
            continue;
        };
        let size = meta.len();
        let modified = meta
            .modified()
            .ok()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |since| since.as_secs());
        // A file that is unchanged is not read again; one whose tags cannot be read is seen
        // without them, so a song already known for it keeps its row and no new row is made.
        let tags = if known.get(&path) == Some(&(size, modified)) {
            None
        } else {
            read(&path)
        };
        seen.push(SeenFile {
            path,
            size,
            modified,
            tags,
        });
    }
    if stop.load(Ordering::SeqCst) {
        return Ok(());
    }
    store.reconcile(id, library.root(), &seen)
}
