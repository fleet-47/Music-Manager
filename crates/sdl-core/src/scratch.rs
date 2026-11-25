//! The scratch area (H7): `<music_root>/.sdl-tmp/`, the one place temp folders are made.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use tempfile::TempDir;

/// The area's name under the music root. It starts with a dot, so it is never a library (F12).
const AREA: &str = ".sdl-tmp";

/// Making a folder and removing the area never overlap, so the area is never removed between a
/// folder's making of it and of its folder.
static AREA_LOCK: Mutex<()> = Mutex::new(());

/// A temp folder inside the scratch area that removes itself when dropped. The area is removed
/// when the last folder goes: dropping removes the area too if nothing else is in it.
#[derive(Debug)]
pub struct ScratchFolder {
    folder: Option<TempDir>,
    path: PathBuf,
    area: PathBuf,
}

impl ScratchFolder {
    /// Make a new temp folder under `<music_root>/.sdl-tmp/`, making the area when it is not there.
    ///
    /// # Errors
    /// The area or the folder could not be made.
    pub fn new(music_root: &Path) -> io::Result<Self> {
        let area = music_root.join(AREA);
        let _guard = AREA_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        std::fs::create_dir_all(&area)?;
        let folder = TempDir::new_in(&area)?;
        Ok(Self {
            path: folder.path().to_owned(),
            folder: Some(folder),
            area,
        })
    }

    /// The folder's path.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for ScratchFolder {
    fn drop(&mut self) {
        let _guard = AREA_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        drop(self.folder.take());
        // Fails while another folder is in the area, which is the point.
        drop(std::fs::remove_dir(&self.area));
    }
}
