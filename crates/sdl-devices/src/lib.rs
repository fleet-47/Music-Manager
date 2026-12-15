//! Destinations (F10): the players plugged in right now as one watched value ([`players`]), mounting
//! and ejecting them, one sync to a player or a folder from plan to clean-up ([`plan`],
//! [`DestinationSync`]), and import from a player as a source ([`import`]).
//!
//! Uses `sdl-library` through its public interface: the converter and playlist writing. Drives are
//! found, mounted and ejected through one seam with an adapter per system (`diskutil` on macOS,
//! `UDisks2` on Linux); nothing is formatted, and nothing is deleted except the items a player's
//! clean-up names; [`eject`] only unmounts.
//!
//! Names that start with a dot are never copied, in either direction.

use std::path::PathBuf;

mod eject;
mod import;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
mod paths;
mod players;
mod sync;

/// The players' adapter for the system `sdl` is compiled for.
#[cfg(target_os = "linux")]
use linux as system;
/// The players' adapter for the system `sdl` is compiled for.
#[cfg(target_os = "macos")]
use macos as system;

pub use eject::eject;
pub use import::import;
pub use players::{folders, mount, players};
pub use sync::{
    DestinationSync, Finished, SendPlaylist, SendSong, SyncFile, Target, WriteOutcome, plan,
};

/// Errors from the devices crate. Messages are plain words fit for the error popup.
#[derive(Debug, thiserror::Error)]
pub enum DevicesError {
    /// The system's way to the players (`diskutil` on macOS, `UDisks2` on Linux) could not be
    /// used or reported failure.
    #[error("{tool} {action} failed: {message}")]
    System {
        /// What was asked, as the owner may know it (`diskutil`, `UDisks2`).
        tool: &'static str,
        /// What it was asked to do.
        action: &'static str,
        /// Reason.
        message: String,
    },
    /// Watching for players that come and go failed.
    #[error("cannot watch for devices: {0}")]
    Watch(String),
    /// File system failure.
    #[error("{path}: {source}")]
    Io {
        /// Path concerned.
        path: PathBuf,
        /// Cause.
        source: std::io::Error,
    },
    /// A failure in `sdl-library` (converter, playlists, tags).
    #[error(transparent)]
    Library(#[from] sdl_library::LibraryError),
}

/// Test helpers shared by the modules' tests.
#[cfg(test)]
mod testing {
    use std::path::Path;

    /// A small, valid MP3 file: an `ID3v2.3` tag with the given text frames (none when all are
    /// `None`), then 20 silent MPEG-1 layer 3 frames.
    pub(crate) fn mp3(title: Option<&str>, artist: Option<&str>, album: Option<&str>) -> Vec<u8> {
        let mut frames = Vec::new();
        for (id, text) in [("TIT2", title), ("TPE1", artist), ("TALB", album)] {
            if let Some(text) = text {
                let body_len = u32::try_from(text.len().saturating_add(1)).unwrap_or(0);
                frames.extend_from_slice(id.as_bytes());
                frames.extend_from_slice(&body_len.to_be_bytes());
                frames.extend_from_slice(&[0, 0, 0]);
                frames.extend_from_slice(text.as_bytes());
            }
        }
        let mut file = Vec::new();
        if !frames.is_empty() {
            let size = u32::try_from(frames.len()).unwrap_or(0);
            let syncsafe = [
                u8::try_from((size >> 21) & 0x7f).unwrap_or(0),
                u8::try_from((size >> 14) & 0x7f).unwrap_or(0),
                u8::try_from((size >> 7) & 0x7f).unwrap_or(0),
                u8::try_from(size & 0x7f).unwrap_or(0),
            ];
            file.extend_from_slice(b"ID3\x03\x00\x00");
            file.extend_from_slice(&syncsafe);
            file.extend_from_slice(&frames);
        }
        for _ in 0..20 {
            file.extend_from_slice(&[0xff, 0xfb, 0x90, 0x00]);
            file.extend_from_slice(&[0_u8; 413]);
        }
        file
    }

    /// Write `content` at `path`, making its folders.
    pub(crate) fn put(path: &Path, content: &[u8]) -> Result<(), std::io::Error> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, content)
    }

    /// Run `work` on a runtime whose only blocking thread is held, and answer what it gave.
    /// Work that is on the blocking pool cannot finish while the pool is held; work that blocks
    /// the async task itself finishes at once. `while_held` runs while the work is still waiting
    /// for the pool, to look at what it has done so far. The error says which went wrong.
    ///
    /// # Errors
    /// `work` finished while the blocking pool was held: it did file work on the async task.
    pub(crate) fn off_the_async_task<F, Fut>(
        work: F,
        while_held: impl FnOnce(),
    ) -> Result<Fut::Output, String>
    where
        F: FnOnce() -> Fut,
        Fut: std::future::Future,
    {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .max_blocking_threads(1)
            .enable_time()
            .build()
            .map_err(|error| error.to_string())?;
        runtime.block_on(async {
            let (started_tx, started_rx) = std::sync::mpsc::channel::<()>();
            let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
            let holder = tokio::task::spawn_blocking(move || {
                let _ = started_tx.send(());
                let _ = release_rx.recv();
            });
            started_rx.recv().map_err(|error| error.to_string())?;
            let mut running = Box::pin(work());
            let early =
                tokio::time::timeout(std::time::Duration::from_millis(150), &mut running).await;
            if early.is_ok() {
                let _ = release_tx.send(());
                return Err("it finished while the blocking pool was held: its file work runs on the async task".to_owned());
            }
            while_held();
            let _ = release_tx.send(());
            holder.await.map_err(|error| error.to_string())?;
            Ok(running.await)
        })
    }
}
