//! Clean up and eject (F10), two separate steps: remove the items macOS and Linux leave on a
//! device; unmount it.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use sdl_core::Device;
use walkdir::WalkDir;

use crate::paths::io_err;
use crate::players::{Presence, presence};
use crate::{DevicesError, system};

/// The start of the name of a trash folder a Linux file manager makes in a volume's root
/// (`.Trash-<user number>`).
const LINUX_TRASH: &str = ".Trash-";

/// Folders macOS makes in a volume's root.
const ROOT_ITEMS: [&str; 4] = [
    ".Spotlight-V100",
    ".Trashes",
    ".fseventsd",
    ".TemporaryItems",
];

/// The first bytes of an `AppleDouble` file.
const APPLE_DOUBLE: [u8; 4] = [0x00, 0x05, 0x16, 0x07];

/// Eject: unmount the device (the seam's *eject*) and nothing else. When the device is no longer
/// what is mounted there (ejected in Finder or a file manager, or another drive has taken its
/// place), nothing is unmounted and the eject counts as done: the drive is already out (F10
/// "Same drive").
///
/// # Errors
/// [`DevicesError::System`] when the unmount is refused, with the system's own words (for
/// example which program is still using the device).
pub async fn eject(device: &Device) -> Result<(), DevicesError> {
    if presence(device).await? != Presence::Same {
        return Ok(());
    }
    system::eject(device).await
}

/// The file-system half of the clean-up, on the tree under `root`.
pub(crate) fn clean_up(root: &Path, written: &[PathBuf]) -> Result<(), DevicesError> {
    for name in ROOT_ITEMS {
        let path = root.join(name);
        let removed = match path.symlink_metadata() {
            Ok(meta) if meta.is_dir() => std::fs::remove_dir_all(&path),
            Ok(_) => std::fs::remove_file(&path),
            Err(error) => Err(error),
        };
        match removed {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                return Err(io_err(&path)(error));
            }
            _ => {}
        }
    }
    for entry in std::fs::read_dir(root).map_err(io_err(root))? {
        let entry = entry.map_err(io_err(root))?;
        let path = entry.path();
        let is_trash = entry.file_name().to_string_lossy().starts_with(LINUX_TRASH)
            && entry.file_type().map_err(io_err(&path))?.is_dir();
        if is_trash {
            std::fs::remove_dir_all(&path).map_err(io_err(&path))?;
        }
    }
    let written: HashSet<&Path> = written.iter().map(PathBuf::as_path).collect();
    let mut doomed = Vec::new();
    for entry in WalkDir::new(root) {
        let entry = entry.map_err(|error| DevicesError::Io {
            path: error.path().unwrap_or(root).to_path_buf(),
            source: error.into(),
        })?;
        if !entry.file_type().is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy();
        let is_ours = name
            .strip_prefix("._")
            .is_some_and(|wrote| written.contains(entry.path().with_file_name(wrote).as_path()))
            && starts_with_apple_double(entry.path()).map_err(io_err(entry.path()))?;
        if name == ".DS_Store" || is_ours {
            doomed.push(entry.into_path());
        }
    }
    for path in doomed {
        std::fs::remove_file(&path).map_err(io_err(&path))?;
    }
    Ok(())
}

fn starts_with_apple_double(path: &Path) -> std::io::Result<bool> {
    use std::io::Read;
    let mut head = [0_u8; 4];
    let mut file = std::fs::File::open(path)?;
    match file.read_exact(&mut head) {
        Ok(()) => Ok(head == APPLE_DOUBLE),
        Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => Ok(false),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    fn put(path: &Path, content: &[u8]) -> TestResult {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, content)?;
        Ok(())
    }

    #[test]
    fn clean_up_removes_the_macos_items_and_only_the_dot_underscore_files_this_run_wrote()
    -> TestResult {
        let dev = tempfile::tempdir()?;
        let root = dev.path();
        for name in ROOT_ITEMS {
            put(&root.join(name).join("inside/x"), b"x")?;
        }
        put(&root.join(".DS_Store"), b"x")?;
        put(&root.join("Music/A/.DS_Store"), b"x")?;
        let mut signature = APPLE_DOUBLE.to_vec();
        signature.extend_from_slice(b"rest of the AppleDouble header");
        // Written by this run, right signature: goes.
        let wrote = root.join("Music/A/Al/new.mp3");
        put(&wrote, b"audio")?;
        put(&root.join("Music/A/Al/._new.mp3"), &signature)?;
        // Not written by this run (an earlier copy, or a player's): stays.
        put(&root.join("Music/A/Al/old.mp3"), b"audio")?;
        put(&root.join("Music/A/Al/._old.mp3"), &signature)?;
        // Written by this run but not an AppleDouble file: stays.
        let wrote_too = root.join("Music/A/Al/other.mp3");
        put(&wrote_too, b"audio")?;
        put(
            &root.join("Music/A/Al/._other.mp3"),
            b"something else entirely",
        )?;
        // Too short to carry a signature: stays.
        let short = root.join("Music/A/Al/short.mp3");
        put(&short, b"audio")?;
        put(&root.join("Music/A/Al/._short.mp3"), &[0, 5])?;
        // A hidden folder that is not on the list: stays, and so does its content.
        put(&root.join(".diskos/keep"), b"x")?;

        // A folder this run made, and one it did not: only the first one's `._` file goes.
        put(&root.join("Music/._A"), &signature)?;
        put(&root.join("Music/._B"), &signature)?;
        std::fs::create_dir_all(root.join("Music/B"))?;

        clean_up(
            root,
            &[wrote.clone(), wrote_too, short, root.join("Music/A")],
        )?;
        assert!(
            !root.join("Music/._A").exists(),
            "beside a folder this run made"
        );
        assert!(
            root.join("Music/._B").exists(),
            "beside a folder it did not make"
        );

        for name in ROOT_ITEMS {
            assert!(!root.join(name).exists(), "{name}");
        }
        assert!(!root.join(".DS_Store").exists());
        assert!(!root.join("Music/A/.DS_Store").exists());
        assert!(!root.join("Music/A/Al/._new.mp3").exists());
        assert!(wrote.exists());
        assert!(root.join("Music/A/Al/._old.mp3").exists());
        assert!(root.join("Music/A/Al/._other.mp3").exists());
        assert!(root.join("Music/A/Al/._short.mp3").exists());
        assert!(root.join("Music/A/Al/old.mp3").exists());
        assert!(root.join(".diskos/keep").exists());
        Ok(())
    }

    #[test]
    fn clean_up_removes_every_linux_trash_folder_at_the_root_and_none_below_it() -> TestResult {
        let dev = tempfile::tempdir()?;
        let root = dev.path();
        put(&root.join(".Trash-1000/files/x.mp3"), b"x")?;
        put(&root.join(".Trash-501/info/x.trashinfo"), b"x")?;
        // Not at the root: stays.
        put(&root.join("Music/.Trash-1000/files/x.mp3"), b"x")?;
        clean_up(root, &[])?;
        assert!(!root.join(".Trash-1000").exists());
        assert!(!root.join(".Trash-501").exists());
        assert!(root.join("Music/.Trash-1000/files/x.mp3").exists());
        Ok(())
    }

    #[test]
    fn a_clean_device_is_left_alone() -> TestResult {
        let dev = tempfile::tempdir()?;
        put(&dev.path().join("Music/A/Al/x.opus"), b"x")?;
        clean_up(dev.path(), &[])?;
        assert!(dev.path().join("Music/A/Al/x.opus").exists());
        Ok(())
    }

    fn device_at(path: &Path) -> Device {
        Device {
            name: "TESTDEV".into(),
            mount_point: path.to_path_buf(),
            volume_uuid: None,
            free_bytes: 0,
            size_bytes: None,
            disk_image: false,
            not_mounted: None,
        }
    }

    #[tokio::test]
    async fn eject_of_a_place_where_the_device_is_not_mounted_is_done_and_cleans_nothing()
    -> TestResult {
        let dev = tempfile::tempdir()?;
        put(&dev.path().join(".Trashes/501/x"), b"x")?;
        // A plain folder is not the device's volume: nothing is unmounted, and nothing is cleaned.
        eject(&device_at(dev.path())).await?;
        assert!(dev.path().join(".Trashes/501/x").exists());
        eject(&device_at(&dev.path().join("unplugged"))).await?;
        Ok(())
    }
}
