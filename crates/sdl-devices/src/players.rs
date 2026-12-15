//! The players plugged in right now (F10), whichever system `sdl` runs on: one watched value that
//! always holds the current list, mounting one, and a player's top-level folders.
//!
//! Behind them is one seam with an adapter per system ([`crate::system`]), chosen when `sdl` is
//! compiled. Its five operations: *list* the players, *mount* one, *eject* one, *same drive*
//! (what is at a player's mount point now) and word that the list may have changed.

use std::any::Any;
use std::path::Path;
use std::sync::Arc;

use futures::future::Either;
use sdl_core::Device;
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::sync::watch;

use crate::paths::io_err;
use crate::{DevicesError, system};

/// What is at a device's mount point now, compared with the device a run used (F10 "Same drive").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Presence {
    /// The same volume is still mounted there.
    Same,
    /// Another volume is mounted there.
    Other,
    /// No volume is mounted there: the drive is out, or the place is a plain folder.
    NotAVolume,
}

/// Word that the list of players may have changed, as an adapter gives it. Dropping it stops
/// whatever the adapter set up to watch.
pub(crate) struct Changes {
    _source: Box<dyn Any + Send>,
    told: UnboundedReceiver<()>,
}

impl std::fmt::Debug for Changes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Changes").finish_non_exhaustive()
    }
}

impl Changes {
    /// `told` receives a word at each possible change; `source` is what the adapter keeps alive
    /// for as long as it watches.
    pub(crate) fn new(source: impl Any + Send, told: UnboundedReceiver<()>) -> Self {
        Self {
            _source: Box::new(source),
            told,
        }
    }

    /// Wait until the list may have changed. `None` when the watch has ended. A burst of changes
    /// may arrive as several wake-ups.
    pub(crate) async fn changed(&mut self) -> Option<()> {
        self.told.recv().await
    }
}

/// What is at `device`'s mount point now (the seam's *same drive*).
pub(crate) async fn presence(device: &Device) -> Result<Presence, DevicesError> {
    system::same_drive(device).await
}

/// The players plugged in right now, as one watched value (F10): the receiver always holds the
/// current list (mounted players, then plugged-in ones that are not mounted) and is told when it
/// changes. The system's adapter says when the list may have changed, and it is listed again
/// each time, until the last receiver is dropped. A listing that fails leaves the value as it was.
///
/// # Errors
/// [`DevicesError::Watch`] when the watch cannot be set up; the errors of the first listing.
pub async fn players() -> Result<watch::Receiver<Arc<[Device]>>, DevicesError> {
    // Watching starts before the first listing, so no change falls between the two.
    watching(system::changes().await?, system::list).await
}

/// [`players`] with `changes` as the word of change and `lister` as the listing.
async fn watching<F, Fut>(
    mut changes: Changes,
    lister: F,
) -> Result<watch::Receiver<Arc<[Device]>>, DevicesError>
where
    F: Fn() -> Fut + Send + 'static,
    Fut: Future<Output = Result<Vec<Device>, DevicesError>> + Send,
{
    let (sender, receiver) = watch::channel(Arc::<[Device]>::from(lister().await?));
    tokio::spawn(async move {
        loop {
            let ready = matches!(
                futures::future::select(Box::pin(sender.closed()), Box::pin(changes.changed()))
                    .await,
                Either::Right((Some(()), _))
            );
            if !ready {
                break;
            }
            // A burst of changes is one listing.
            while changes.told.try_recv().is_ok() {}
            if let Ok(list) = lister().await {
                sender.send_if_modified(|current| {
                    let same = **current == *list.as_slice();
                    if !same {
                        *current = Arc::from(list);
                    }
                    !same
                });
            }
        }
    });
    Ok(receiver)
}

/// Mount a not-mounted device and answer it as mounted, with its mount point, free space and
/// identity. A device that is already mounted is returned as it is.
///
/// # Errors
/// [`DevicesError::System`] with the system's own words when the mount is refused, or when the
/// mounted volume cannot be read.
pub async fn mount(device: &Device) -> Result<Device, DevicesError> {
    match &device.not_mounted {
        Some(id) => system::mount(device, id).await,
        None => Ok(device.clone()),
    }
}

/// The device's top-level folders (folders directly in its root, not starting with a dot), sorted,
/// for the From device tick list (F10).
///
/// # Errors
/// [`DevicesError::Io`] when the device's root cannot be read.
pub async fn folders(device: &Device) -> Result<Vec<String>, DevicesError> {
    let root = device.mount_point.clone();
    tokio::task::spawn_blocking(move || folders_in(&root))
        .await
        .map_err(|error| {
            DevicesError::Library(sdl_library::LibraryError::Task(error.to_string()))
        })?
}

fn folders_in(root: &Path) -> Result<Vec<String>, DevicesError> {
    let mut names = Vec::new();
    for entry in std::fs::read_dir(root).map_err(io_err(root))? {
        let entry = entry.map_err(io_err(root))?;
        let is_folder = entry.file_type().map_err(io_err(&entry.path()))?.is_dir();
        if let (true, Ok(name)) = (is_folder, entry.file_name().into_string())
            && !name.starts_with('.')
        {
            names.push(name);
        }
    }
    names.sort();
    Ok(names)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use tokio::sync::mpsc::unbounded_channel;

    use super::*;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    fn player(name: &str, mount_point: &Path) -> Device {
        Device {
            name: name.into(),
            mount_point: mount_point.to_path_buf(),
            volume_uuid: None,
            free_bytes: 0,
            size_bytes: None,
            disk_image: false,
            not_mounted: None,
        }
    }

    #[tokio::test]
    async fn a_mounted_device_is_not_mounted_again() -> TestResult {
        let device = player("SDLTEST", Path::new("/Volumes/SDLTEST"));
        assert_eq!(mount(&device).await?, device);
        Ok(())
    }

    #[test]
    fn a_players_folders_are_its_top_level_folders_sorted_without_dot_names_read_off_the_async_task()
    -> TestResult {
        let dir = tempfile::tempdir()?;
        for name in ["Podcasts", "Music", ".Trashes", ".fseventsd"] {
            std::fs::create_dir(dir.path().join(name))?;
        }
        std::fs::write(dir.path().join("readme.txt"), b"x")?;
        std::fs::create_dir_all(dir.path().join("Music/Deep"))?;
        let player = player("SNOWSKY", dir.path());
        let listed = crate::testing::off_the_async_task(|| folders(&player), || {})?;
        assert_eq!(listed?, ["Music", "Podcasts"]);
        Ok(())
    }

    /// Stands in for an adapter's listing: every folder in `dir` is a player named after it.
    fn players_named_by_folders(
        dir: &Path,
    ) -> std::future::Ready<Result<Vec<Device>, DevicesError>> {
        std::future::ready(folders_in(dir).map(|names| {
            names
                .into_iter()
                .map(|name| player(&name, &dir.join(&name)))
                .collect()
        }))
    }

    #[tokio::test]
    async fn the_players_are_one_value_that_holds_the_list_and_changes_when_told_a_volume_came_or_went()
    -> TestResult {
        let dir = tempfile::tempdir()?;
        let folder = dir.path().to_path_buf();
        // Stands in for an adapter's word of change.
        let (tell, told) = unbounded_channel();
        let mut players = watching(Changes::new((), told), move || {
            players_named_by_folders(&folder)
        })
        .await?;
        let names = |players: &watch::Receiver<Arc<[Device]>>| {
            players
                .borrow()
                .iter()
                .map(|device| device.name.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(names(&players), Vec::<String>::new());
        std::fs::create_dir(dir.path().join("SNOWSKY"))?;
        tell.send(())?;
        tokio::time::timeout(
            Duration::from_secs(10),
            players.wait_for(|list| !list.is_empty()),
        )
        .await??;
        assert_eq!(names(&players), ["SNOWSKY"]);
        std::fs::remove_dir(dir.path().join("SNOWSKY"))?;
        tell.send(())?;
        tokio::time::timeout(
            Duration::from_secs(10),
            players.wait_for(|list| list.is_empty()),
        )
        .await??;
        Ok(())
    }
}
