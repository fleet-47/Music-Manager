//! Import from a player (F4, F10): audio on a player copied into the library. A source.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};

use futures::stream::unfold;
use sdl_core::format::is_audio_file;
use sdl_core::landing::{self, Landing};
use sdl_core::place::component;
use sdl_core::{Device, Entry, ErrorInfo, Format, Library, Page, Pages, SongSource, WantedSong};
use sdl_library::{LibraryError, tags};
use walkdir::WalkDir;

use crate::DevicesError;
use crate::paths::{existing_in_any_format, io_err, stays_inside};

/// Folder of the library that holds files whose tags do not say where they belong.
const UNSORTED: &str = "Unsorted";

/// Entries in one page.
const PAGE: usize = 50;

/// Import from `player`: the `.opus`, `.mp3` and `.m4a` files under its ticked top-level
/// `folders` are copied into `library` at the place their tags give (album artist, album and
/// title); a file with no title or artist goes to `<library folder>/Unsorted/<its path on the
/// player>`. A file whose place is taken, in any format, is skipped. Names that start with a dot
/// are never copied. Answers with pages of the songs brought in; an error ends the stream.
pub fn import(player: Device, folders: Vec<String>, library: Library) -> Pages {
    struct Import {
        mount: PathBuf,
        folders: Vec<String>,
        library: Library,
        queue: Option<VecDeque<PathBuf>>,
    }
    let state = Import {
        mount: player.mount_point,
        folders,
        library,
        queue: None,
    };
    Box::pin(unfold(Some(state), |state| async move {
        let mut state = state?;
        loop {
            let mut queue = if let Some(queue) = state.queue.take() {
                queue
            } else {
                let (mount, folders) = (state.mount.clone(), state.folders.clone());
                match blocking(move || scan(&mount, &folders)).await {
                    Ok(files) => files.into(),
                    Err(error) => return Some((Err(notice(&error)), None)),
                }
            };
            if queue.is_empty() {
                return None;
            }
            let batch: Vec<PathBuf> = queue.drain(..queue.len().min(PAGE)).collect();
            state.queue = Some(queue);
            let (mount, library) = (state.mount.clone(), state.library.clone());
            match blocking(move || bring_in(&mount, &library, &batch)).await {
                Ok(page) if page.entries.is_empty() => {}
                Ok(page) => return Some((Ok(page), Some(state))),
                Err(error) => return Some((Err(notice(&error)), None)),
            }
        }
    }))
}

async fn blocking<T, F>(work: F) -> Result<T, DevicesError>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, DevicesError> + Send + 'static,
{
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|error| DevicesError::Library(LibraryError::Task(error.to_string())))?
}

fn notice(error: &DevicesError) -> ErrorInfo {
    ErrorInfo {
        message: format!("Import stopped: {error}"),
        advice: "Check that the player is still connected, then try again.".to_owned(),
    }
}

/// The audio files under the ticked folders, in order, without dot names.
fn scan(mount: &Path, folders: &[String]) -> Result<Vec<PathBuf>, DevicesError> {
    let mut files = Vec::new();
    for folder in folders {
        if !stays_inside(Path::new(folder)) {
            continue;
        }
        let root = mount.join(folder);
        let walk = WalkDir::new(&root)
            .sort_by_file_name()
            .into_iter()
            .filter_entry(|entry| !entry.file_name().to_string_lossy().starts_with('.'));
        for entry in walk {
            let entry = entry.map_err(|error| DevicesError::Io {
                path: error.path().unwrap_or(&root).to_path_buf(),
                source: error.into(),
            })?;
            if entry.file_type().is_file() && is_audio_file(entry.path()) {
                files.push(entry.into_path());
            }
        }
    }
    Ok(files)
}

/// Copy each file to its place; the page names the songs brought in.
fn bring_in(mount: &Path, library: &Library, files: &[PathBuf]) -> Result<Page, DevicesError> {
    let mut page = Page::default();
    for file in files {
        let Some(format) = Format::of(file) else {
            continue;
        };
        let destination = match tags::place_from_tags(file, library) {
            Ok(Some(place)) => place.path(format),
            // A file whose tags cannot be read has no title or artist to go by: like an untagged
            // file it goes to `Unsorted`.
            Ok(None) | Err(LibraryError::Tag { .. }) => unsorted_path(library, mount, file, format),
            Err(other) => return Err(other.into()),
        };
        if existing_in_any_format(&destination)?.is_some() {
            continue;
        }
        if copy_in(file, &destination).map_err(io_err(&destination))? == landing::Landed::Written {
            page.entries
                .push(Entry::Wanted(Box::new(wanted(file, &destination))));
        }
    }
    Ok(page)
}

/// `<library folder>/Unsorted/<path of file relative to the player's root>`, every component made
/// safe; a component that is empty once made safe becomes `_`.
fn unsorted_path(library: &Library, mount: &Path, file: &Path, format: Format) -> PathBuf {
    let mut destination = library.root().join(UNSORTED);
    if let Some(folders) = file.strip_prefix(mount).ok().and_then(Path::parent) {
        for part in folders.components() {
            destination.push(safe_part(&part.as_os_str().to_string_lossy()));
        }
    }
    let stem = file
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    destination.push(format!("{}.{}", safe_part(&stem), format.extension()));
    destination
}

fn safe_part(name: &str) -> String {
    let safe = component(name);
    if safe.is_empty() {
        "_".to_owned()
    } else {
        safe
    }
}

fn copy_in(source: &Path, destination: &Path) -> std::io::Result<landing::Landed> {
    let mut part = landing::part_beside(destination)?;
    std::io::copy(&mut std::fs::File::open(source)?, part.as_file_mut())?;
    landing::land(part.into_temp_path(), destination, Landing::Library)
}

/// The song a copied file is, from its tags; the file's name when it has no title.
fn wanted(file: &Path, destination: &Path) -> WantedSong {
    let read = tags::read(file).unwrap_or_default();
    let stem = file
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    WantedSong {
        source: SongSource::Link {
            item_url: format!("file://{}", destination.display()),
            video_id: String::new(),
            direct: false,
        },
        title: read.title.filter(|title| !title.is_empty()).unwrap_or(stem),
        artists: read.artists,
        album: read.album,
        album_artist: None,
        track_number: None,
        disc_number: None,
        date: None,
        isrc: None,
        duration: None,
        cover_url: None,
    }
}

#[cfg(test)]
mod tests {
    use futures::TryStreamExt as _;
    use sdl_core::{Device, Entry};

    use super::*;
    use crate::testing::{lib, mp3, put};

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    fn player(mount: &std::path::Path) -> Device {
        Device {
            name: "SNOWSKY".into(),
            mount_point: mount.to_path_buf(),
            volume_uuid: None,
            free_bytes: 0,
            disk_image: false,
            not_mounted: None,
        }
    }

    #[tokio::test]
    async fn import_copies_audio_under_the_ticked_folders_to_the_place_its_tags_give() -> TestResult
    {
        let library = tempfile::tempdir()?;
        let dev = tempfile::tempdir()?;
        let tagged = mp3(Some("Song One"), Some("Band"), Some("Rec"));
        let untagged = mp3(None, None, None);
        put(&dev.path().join("Old/tagged.mp3"), &tagged)?;
        put(&dev.path().join("Old/sub/untagged.mp3"), &untagged)?;
        put(
            &dev.path().join("Old/present.mp3"),
            &mp3(Some("Song Two"), Some("Band"), Some("Rec")),
        )?;
        put(&dev.path().join("Old/note.txt"), b"x")?;
        put(&dev.path().join("Other/x.mp3"), &tagged)?;
        put(&library.path().join("Band/Rec/Song Two.opus"), b"already")?;
        let pages: Vec<_> = import(player(dev.path()), vec!["Old".into()], lib(library.path()))
            .try_collect()
            .await
            .map_err(|info| info.message)?;
        let titles: Vec<String> = pages
            .iter()
            .flat_map(|page| &page.entries)
            .map(|entry| match entry {
                Entry::Wanted(song) => song.title.clone(),
                Entry::Delivered(key) => key.clone(),
            })
            .collect();
        assert_eq!(titles, ["untagged", "Song One"]);
        assert_eq!(
            std::fs::read(library.path().join("Band/Rec/Song One.mp3"))?,
            tagged
        );
        assert_eq!(
            std::fs::read(library.path().join("Unsorted/Old/sub/untagged.mp3"))?,
            untagged
        );
        assert!(!library.path().join("Band/Rec/Song Two.mp3").exists());
        assert!(!library.path().join("Band/Rec/x.mp3").exists());
        // The player is untouched.
        assert_eq!(std::fs::read(dev.path().join("Old/tagged.mp3"))?, tagged);
        Ok(())
    }

    #[tokio::test]
    async fn import_never_copies_a_name_that_starts_with_a_dot() -> TestResult {
        let library = tempfile::tempdir()?;
        let dev = tempfile::tempdir()?;
        let tagged = mp3(Some("Song One"), Some("Band"), Some("Rec"));
        put(&dev.path().join("Old/.hidden.mp3"), &tagged)?;
        put(&dev.path().join("Old/._tagged.mp3"), &tagged)?;
        put(&dev.path().join("Old/.dir/x.mp3"), &tagged)?;
        let pages: Vec<_> = import(player(dev.path()), vec!["Old".into()], lib(library.path()))
            .try_collect()
            .await
            .map_err(|info| info.message)?;
        assert_eq!(pages, Vec::<sdl_core::Page>::new());
        assert_eq!(std::fs::read_dir(library.path())?.count(), 0);
        Ok(())
    }
}
