//! Import from a player (F4, F10): a source that lists the audio on a player.

use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use futures::stream::unfold;
use sdl_core::format::is_audio_file;
use sdl_core::{Device, Entry, ErrorInfo, Page, Pages, Route, SongSource, WantedSong};
use sdl_library::{LibraryError, tags};
use walkdir::WalkDir;

use crate::DevicesError;
use crate::eject::clean_up;
use crate::paths::stays_inside;
use crate::volumes::{Presence, presence};

/// The album artist of a file whose tags do not say where it belongs (F10).
const UNSORTED: &str = "Unsorted";

/// Entries in one page.
const PAGE: usize = 50;

/// What a player lists (F4, F10): pages naming the `.opus`, `.mp3` and `.m4a` files under its
/// ticked top-level `folders`, each a wanted song from the file's tags with the route *this
/// file*. Copies and writes nothing. `delivered` are the keys the player delivered before.
pub fn import(
    player: Device,
    folders: Vec<String>,
    delivered: impl IntoIterator<Item = String>,
) -> Pages {
    import_with(
        player,
        folders,
        delivered.into_iter().collect(),
        |device| async move { presence(&device).await },
    )
}

/// [`import`], given how to ask what is at the player's mount point now.
fn import_with<P, F>(
    player: Device,
    folders: Vec<String>,
    delivered: HashSet<String>,
    presence: P,
) -> Pages
where
    P: Fn(Device) -> F + Send + Sync + 'static,
    F: Future<Output = Result<Presence, DevicesError>> + Send,
{
    struct Import {
        player: Device,
        folders: Vec<String>,
        delivered: HashSet<String>,
        queue: Option<VecDeque<PathBuf>>,
    }
    let presence = Arc::new(presence);
    let state = Import {
        player,
        folders,
        delivered,
        queue: None,
    };
    Box::pin(unfold(Some(state), move |state| {
        let presence = Arc::clone(&presence);
        async move {
            let mut state = state?;
            let mut queue = if let Some(queue) = state.queue.take() {
                queue
            } else {
                let (mount, folders) = (state.player.mount_point.clone(), state.folders.clone());
                match blocking(move || scan(&mount, &folders)).await {
                    Ok(files) => files.into(),
                    Err(error) => return Some((Err(notice(&error)), None)),
                }
            };
            if queue.is_empty() {
                // The listing ends with the player's clean-up, if it is still the player.
                let result = clean_up_after(&state.player, presence.as_ref()).await;
                return match result {
                    Ok(()) => None,
                    Err(error) => Some((Err(clean_up_notice(&state.player, &error)), None)),
                };
            }
            let batch: Vec<PathBuf> = queue.drain(..queue.len().min(PAGE)).collect();
            state.queue = Some(queue);
            let (player, delivered) = (state.player.clone(), state.delivered.clone());
            match blocking(move || Ok(list(&player, &delivered, &batch))).await {
                Ok(page) => Some((Ok(page), Some(state))),
                Err(error) => Some((Err(notice(&error)), None)),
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

/// Clean up `player` when the volume at its mount point is still that player.
async fn clean_up_after<P, F>(player: &Device, presence: &P) -> Result<(), DevicesError>
where
    P: Fn(Device) -> F,
    F: Future<Output = Result<Presence, DevicesError>>,
{
    if presence(player.clone()).await? != Presence::Same {
        return Ok(());
    }
    let mount = player.mount_point.clone();
    blocking(move || clean_up(&mount, &[])).await
}

fn clean_up_notice(player: &Device, error: &DevicesError) -> ErrorInfo {
    ErrorInfo {
        message: format!("Clean-up of {} failed: {error}", player.name),
        advice: "Songs were listed all the same. Check that the player is still connected."
            .to_owned(),
    }
}

fn notice(error: &DevicesError) -> ErrorInfo {
    ErrorInfo {
        message: format!("Import stopped: {error}"),
        advice: "Check that the player is still connected, then try again.".to_owned(),
    }
}

/// The audio files under the ticked folders, in order.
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

/// The page naming `files`.
fn list(player: &Device, delivered: &HashSet<String>, files: &[PathBuf]) -> Page {
    let mut page = Page::default();
    for file in files {
        let key = key_of(player, file);
        if delivered.contains(&key) {
            page.entries.push(Entry::Delivered(key));
            continue;
        }
        let Ok(read) = tags::read(file) else {
            page.unreadable = page.unreadable.saturating_add(1);
            continue;
        };
        let named = read.title.as_deref().is_some_and(|title| !title.is_empty())
            && !read.artists.is_empty();
        let (title, album_artist, album) = if named {
            (
                read.title.unwrap_or_default(),
                read.album_artist,
                read.album,
            )
        } else {
            (
                file.file_stem()
                    .map(|stem| stem.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                Some(UNSORTED.to_owned()),
                file.parent()
                    .and_then(Path::file_name)
                    .map(|folder| folder.to_string_lossy().into_owned()),
            )
        };
        let song = WantedSong {
            source: SongSource::File { key },
            title,
            artists: read.artists,
            album,
            album_artist,
            track_number: read.track_number,
            disc_number: read.disc_number,
            date: read.date,
            isrc: read.isrc,
            duration: read.duration,
            cover_url: None,
        };
        page.entries.push(Entry::Wanted {
            song: Box::new(song),
            route: Route::File { path: file.clone() },
        });
    }
    page
}

/// `<player ID>:<path relative to the player, with forward slashes>`.
fn key_of(player: &Device, file: &Path) -> String {
    let relative = file.strip_prefix(&player.mount_point).unwrap_or(file);
    let parts: Vec<String> = relative
        .components()
        .map(|part| part.as_os_str().to_string_lossy().into_owned())
        .collect();
    format!("{}:{}", player.id(), parts.join("/"))
}

#[cfg(test)]
mod tests {
    use futures::{StreamExt as _, TryStreamExt as _};
    use sdl_core::{Entry, Route, SongSource};

    use super::*;
    use crate::testing::{mp3, put};
    use crate::volumes::Presence;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    fn player(mount: &Path) -> Device {
        Device {
            name: "SNOWSKY".into(),
            mount_point: mount.to_path_buf(),
            volume_uuid: None,
            free_bytes: 0,
            size_bytes: None,
            disk_image: false,
            not_mounted: None,
        }
    }

    async fn listed(
        dev: &Path,
        folders: &[&str],
        delivered: &[&str],
    ) -> Result<Vec<sdl_core::Page>, Box<dyn std::error::Error>> {
        let folders = folders.iter().map(|folder| (*folder).to_owned()).collect();
        let delivered: Vec<String> = delivered.iter().map(|key| (*key).to_owned()).collect();
        Ok(import(player(dev), folders, delivered)
            .try_collect()
            .await
            .map_err(|info| info.message)?)
    }

    #[tokio::test]
    async fn import_lists_each_audio_file_under_the_ticked_folders_as_a_wanted_song_from_its_tags()
    -> TestResult {
        let library = tempfile::tempdir()?;
        let dev = tempfile::tempdir()?;
        put(
            &dev.path().join("Old/one.mp3"),
            &mp3(Some("Song One"), Some("Band"), Some("Rec")),
        )?;
        put(
            &dev.path().join("Old/sub/two.mp3"),
            &mp3(Some("Song Two"), Some("Other"), Some("Disc")),
        )?;
        put(&dev.path().join("Old/note.txt"), b"x")?;
        put(
            &dev.path().join("Elsewhere/x.mp3"),
            &mp3(Some("X"), Some("Y"), Some("Z")),
        )?;
        let pages = listed(dev.path(), &["Old"], &[]).await?;
        let entries: Vec<&Entry> = pages.iter().flat_map(|page| &page.entries).collect();
        let Some(
            [
                Entry::Wanted {
                    song: one,
                    route: one_route,
                },
                Entry::Wanted {
                    song: two,
                    route: two_route,
                },
            ],
        ) = Some(entries.as_slice())
        else {
            return Err(format!("two wanted songs expected, got {entries:?}").into());
        };
        assert_eq!(
            one.source,
            SongSource::File {
                key: "SNOWSKY:Old/one.mp3".into()
            }
        );
        assert_eq!(
            two.source,
            SongSource::File {
                key: "SNOWSKY:Old/sub/two.mp3".into()
            }
        );
        assert_eq!(
            one_route,
            &Route::File {
                path: dev.path().join("Old/one.mp3")
            }
        );
        assert_eq!(
            two_route,
            &Route::File {
                path: dev.path().join("Old/sub/two.mp3")
            }
        );
        assert_eq!(one.title, "Song One");
        assert_eq!(one.artists, ["Band"]);
        assert_eq!(one.album.as_deref(), Some("Rec"));
        assert_eq!(std::fs::read_dir(library.path())?.count(), 0);
        Ok(())
    }

    #[tokio::test]
    async fn a_delivered_file_is_named_by_its_key_alone_an_unreadable_one_is_counted_and_dot_names_are_left_out()
    -> TestResult {
        let dev = tempfile::tempdir()?;
        let tagged = mp3(Some("Song One"), Some("Band"), Some("Rec"));
        put(&dev.path().join("Old/a.mp3"), &tagged)?;
        // Not audio at all: it would fail to read, so listing it by key proves it was not read.
        put(&dev.path().join("Old/b.mp3"), b"not audio")?;
        put(&dev.path().join("Old/c.mp3"), b"not audio")?;
        put(&dev.path().join("Old/.hidden.mp3"), &tagged)?;
        put(&dev.path().join("Old/._a.mp3"), &tagged)?;
        put(&dev.path().join("Old/.dir/x.mp3"), &tagged)?;
        let pages = listed(dev.path(), &["Old"], &["SNOWSKY:Old/b.mp3"]).await?;
        let entries: Vec<String> = pages
            .iter()
            .flat_map(|page| &page.entries)
            .map(|entry| match entry {
                Entry::Wanted { song, .. } => format!("wanted {}", song.title),
                Entry::Delivered(key) => format!("delivered {key}"),
            })
            .collect();
        assert_eq!(entries, ["wanted Song One", "delivered SNOWSKY:Old/b.mp3"]);
        assert_eq!(pages.iter().map(|page| page.unreadable).sum::<usize>(), 1);
        Ok(())
    }

    #[tokio::test]
    async fn a_file_with_no_title_or_no_artist_is_listed_under_unsorted_with_its_folders_name_as_album()
    -> TestResult {
        let dev = tempfile::tempdir()?;
        put(
            &dev.path().join("Old/sub/untagged.mp3"),
            &mp3(None, None, None),
        )?;
        put(
            &dev.path().join("Old/noartist.mp3"),
            &mp3(Some("Has A Title"), None, Some("Tagged Album")),
        )?;
        let pages = listed(dev.path(), &["Old"], &[]).await?;
        let songs: Vec<(String, Option<String>, Option<String>)> = pages
            .iter()
            .flat_map(|page| &page.entries)
            .filter_map(|entry| match entry {
                Entry::Wanted { song, .. } => Some((
                    song.title.clone(),
                    song.album_artist.clone(),
                    song.album.clone(),
                )),
                Entry::Delivered(_) => None,
            })
            .collect();
        let unsorted = |title: &str, album: &str| {
            (
                title.to_owned(),
                Some("Unsorted".to_owned()),
                Some(album.to_owned()),
            )
        };
        assert_eq!(
            songs,
            [unsorted("noartist", "Old"), unsorted("untagged", "sub")]
        );
        Ok(())
    }

    /// A player's folder that cannot be emptied, which makes its clean-up fail.
    fn stuck(dev: &Path) -> Result<(), Box<dyn std::error::Error>> {
        use std::os::unix::fs::PermissionsExt as _;
        put(&dev.join(".Trashes/x"), b"x")?;
        std::fs::set_permissions(dev, std::fs::Permissions::from_mode(0o555))?;
        Ok(())
    }

    fn at(
        presence: Presence,
    ) -> impl Fn(Device) -> std::future::Ready<Result<Presence, DevicesError>> + Send + Sync + 'static
    {
        move |_| std::future::ready(Ok(presence))
    }

    #[tokio::test]
    async fn the_listing_ends_with_the_players_clean_up_only_while_the_volume_is_still_that_player_and_a_failed_one_is_the_last_item()
    -> TestResult {
        use std::os::unix::fs::PermissionsExt as _;
        let run = |dev: &Path, presence: Presence| {
            import_with(
                player(dev),
                vec!["Old".into()],
                HashSet::new(),
                at(presence),
            )
            .collect::<Vec<_>>()
        };
        let dev = tempfile::tempdir()?;
        put(
            &dev.path().join("Old/one.mp3"),
            &mp3(Some("A"), Some("B"), Some("C")),
        )?;
        put(&dev.path().join(".Trashes/x"), b"x")?;
        put(&dev.path().join("Old/.DS_Store"), b"x")?;
        // Another volume is there now: nothing is touched.
        assert!(
            run(dev.path(), Presence::Other)
                .await
                .iter()
                .all(Result::is_ok)
        );
        assert!(dev.path().join(".Trashes/x").exists());
        // The same player: the items go, and the stream has no error.
        let items = run(dev.path(), Presence::Same).await;
        assert!(items.iter().all(Result::is_ok), "{items:?}");
        assert!(!dev.path().join(".Trashes").exists());
        assert!(!dev.path().join("Old/.DS_Store").exists());
        assert!(dev.path().join("Old/one.mp3").exists());
        // A clean-up that fails is the stream's last item, an error.
        let stuck_dev = tempfile::tempdir()?;
        put(
            &stuck_dev.path().join("Old/one.mp3"),
            &mp3(Some("A"), Some("B"), Some("C")),
        )?;
        stuck(stuck_dev.path())?;
        let items = run(stuck_dev.path(), Presence::Same).await;
        std::fs::set_permissions(stuck_dev.path(), std::fs::Permissions::from_mode(0o755))?;
        assert_eq!(items.len(), 2, "{items:?}");
        assert!(items[0].is_ok());
        let last = items[1].as_ref().err().ok_or("the last item is an error")?;
        assert!(
            last.message.starts_with("Clean-up of SNOWSKY failed"),
            "{}",
            last.message
        );
        Ok(())
    }
}
