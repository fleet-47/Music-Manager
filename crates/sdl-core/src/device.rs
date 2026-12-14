//! Players as the system lists them (F10) and what a destination is sent (F10).

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// An external or removable volume, mounted or not, as the system's players adapter in
/// `sdl-devices` describes it when it is listed. The names in brackets are `diskutil`'s on macOS.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    /// Volume name, as shown to the owner (`VolumeName`).
    pub name: String,
    /// Where it is mounted (`MountPoint`).
    pub mount_point: PathBuf,
    /// Volume UUID, when the volume has one (`VolumeUUID`).
    pub volume_uuid: Option<String>,
    /// Free space in bytes when it was listed (`APFSContainerFree` on APFS, else `FreeSpace`).
    pub free_bytes: u64,
    /// The volume's total size in bytes (`TotalSize`, else `Size`); `None` when it is not
    /// mounted or `diskutil` gave none.
    pub size_bytes: Option<u64>,
    /// A mounted disk image rather than a physical drive (`BusProtocol` is `Disk Image`).
    pub disk_image: bool,
    /// What the system mounts a volume by (`disk4s2` on macOS) when it is plugged in but not
    /// mounted; `None` for a mounted one. Such a device has no mount point and its free space is not known.
    pub not_mounted: Option<String>,
}

impl Device {
    /// The name as shown to the owner: the volume name, followed by " (disk image)" for a mounted
    /// disk image or " (not mounted)" for a volume that is plugged in but not mounted (F10). The
    /// one place this wording lives.
    #[must_use]
    pub fn label(&self) -> String {
        if self.not_mounted.is_some() {
            format!("{} (not mounted)", self.name)
        } else if self.disk_image {
            format!("{} (disk image)", self.name)
        } else {
            self.name.clone()
        }
    }

    /// How the device is remembered: its volume UUID, falling back to its name.
    #[must_use]
    pub fn id(&self) -> &str {
        self.volume_uuid.as_deref().unwrap_or(&self.name)
    }
}

/// What to send from the library: the whole library and/or some playlists (the Destinations form's
/// What tick list). Playlists are named by their file stem, as listed by
/// `sdl_library::playlists::list`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Selection {
    /// Every file of the chosen library ([`crate::library_files`]).
    #[serde(default)]
    pub whole_library: bool,
    /// The ticked playlists' file stems. Their songs are included, and each playlist file is
    /// written beside the converted or copied files.
    #[serde(default)]
    pub playlists: Vec<String>,
}

impl Selection {
    /// Whether nothing is ticked.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        !self.whole_library && self.playlists.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(uuid: Option<&str>) -> Device {
        Device {
            name: "SNOWSKY".into(),
            mount_point: PathBuf::from("/Volumes/SNOWSKY"),
            volume_uuid: uuid.map(str::to_owned),
            free_bytes: 1,
            size_bytes: Some(2),
            disk_image: false,
            not_mounted: None,
        }
    }

    #[test]
    fn id_is_the_uuid_else_the_name() {
        assert_eq!(device(Some("U-1")).id(), "U-1");
        assert_eq!(device(None).id(), "SNOWSKY");
    }

    #[test]
    fn a_volume_that_is_not_mounted_is_labelled_after_its_name() {
        let mut unmounted = device(None);
        unmounted.not_mounted = Some("disk4s2".into());
        assert_eq!(unmounted.label(), "SNOWSKY (not mounted)");
    }

    #[test]
    fn a_disk_image_is_labelled_after_its_name() {
        let mut image = device(None);
        assert_eq!(image.label(), "SNOWSKY");
        image.disk_image = true;
        assert_eq!(image.label(), "SNOWSKY (disk image)");
    }
}
