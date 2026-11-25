//! Destinations (F10): where music goes out to, and what is sent there.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::{Device, Format, Preset, Quality, Selection};

/// A destination's identity (F10): a player's volume ID, falling back to its name; a folder's path.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct DestinationId(pub String);

/// The two kinds of destination (F10).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DestinationKind {
    /// A mounted external or removable volume.
    Player,
    /// A folder.
    Folder,
}

/// A place music goes out to (F10).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Destination {
    /// Its identity.
    pub id: DestinationId,
    /// A player or a folder.
    pub kind: DestinationKind,
    /// Its name as shown to the owner.
    pub name: String,
}

impl Destination {
    /// The destination a listed player is: identified by its volume UUID, else its name, and
    /// named by its volume name alone. Whether it is mounted is never part of the name: the
    /// screen words that from the players in the state ([`Device::label`]).
    #[must_use]
    pub fn player(device: &Device) -> Self {
        Self {
            id: DestinationId(device.id().to_owned()),
            kind: DestinationKind::Player,
            name: device.name.clone(),
        }
    }

    /// The destination a folder is: identified by its path, named after its last component (the
    /// whole path when it has none).
    #[must_use]
    pub fn folder(path: &Path) -> Self {
        let full = path.to_string_lossy().into_owned();
        let name = path
            .file_name()
            .map_or_else(|| full.clone(), |last| last.to_string_lossy().into_owned());
        Self {
            id: DestinationId(full),
            kind: DestinationKind::Folder,
            name,
        }
    }
}

/// What is sent to a destination and how (F10), remembered per destination. It names no library
/// and no direction (F12).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DestinationChoice {
    /// What to send: the whole library and/or some playlists.
    #[serde(default)]
    pub what: Selection,
    /// Format at the destination: `None` copies as is.
    #[serde(default)]
    pub format: Option<Format>,
    /// Quality, when `format` is set.
    #[serde(default)]
    pub quality: Quality,
    /// Keep cover art, when `format` is set.
    #[serde(default = "yes")]
    pub keep_cover: bool,
}

impl DestinationChoice {
    /// The preset to convert with, or `None` when files are copied as they are.
    #[must_use]
    pub fn preset(&self) -> Option<Preset> {
        self.format.map(|format| Preset {
            format,
            quality: self.quality,
            keep_cover: self.keep_cover,
        })
    }
}

impl Default for DestinationChoice {
    fn default() -> Self {
        Self {
            what: Selection {
                whole_library: true,
                playlists: Vec::new(),
            },
            format: None,
            quality: Quality::default(),
            keep_cover: true,
        }
    }
}

const fn yes() -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_destination_sends_the_whole_library_as_is_at_high_quality_with_cover() {
        let choice = DestinationChoice::default();
        assert!(choice.what.whole_library && choice.what.playlists.is_empty());
        assert_eq!(choice.format, None::<Format>);
        assert_eq!(choice.quality, Quality::High);
        assert!(choice.keep_cover);
    }
}
