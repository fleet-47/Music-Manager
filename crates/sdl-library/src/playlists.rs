//! Playlist files (F7): `<library folder>/<List name>.m3u8` pointer files, output only. The file
//! model is `sdl_core::Playlist`; this module writes the file.

use std::path::Path;

use sdl_core::{Format, Place, Playlist, landing};

use crate::{LibraryError, io_err};

/// Write the playlist file `file` in `folder`, rewriting it whole: `#EXTM3U`, `#PLAYLIST:<name>`,
/// then one line per song of `songs`, in the order given, each its place relative to the folder
/// with forward slashes and the extension of the format given with it.
///
/// # Errors
/// [`LibraryError::Io`] when the file cannot be written.
pub fn write(
    folder: &Path,
    file: &str,
    name: &str,
    songs: &[(Place, Format)],
) -> Result<(), LibraryError> {
    let playlist = Playlist {
        name: name.to_owned(),
        entries: songs
            .iter()
            .map(|(place, format)| place.relative(*format))
            .collect(),
    };
    let path = folder.join(file);
    landing::write_atomic(&path, playlist.render().as_bytes()).map_err(io_err(&path))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::{TestResult, lib};

    #[test]
    fn a_playlist_file_has_the_header_then_one_relative_line_per_song_in_the_order_given()
    -> TestResult {
        let root = tempfile::tempdir()?;
        let library = lib(root.path());
        let songs = [
            (Place::new(&library, "B", None, "two", "t2"), Format::Mp3),
            (
                Place::new(&library, "A", Some("Al"), "one", "t1"),
                Format::Opus,
            ),
            (
                Place::new(&library, "A", Some("Al"), "three", "t3"),
                Format::M4a,
            ),
        ];
        write(root.path(), "Road trip.m3u8", "Road trip", &songs)?;
        assert_eq!(
            std::fs::read_to_string(root.path().join("Road trip.m3u8"))?,
            "#EXTM3U\n#PLAYLIST:Road trip\nB/Singles/two.mp3\nA/Al/one.opus\nA/Al/three.m4a\n"
        );
        Ok(())
    }

    #[test]
    fn a_song_whose_place_came_from_a_real_path_is_listed_at_any_depth() -> TestResult {
        let root = tempfile::tempdir()?;
        let library = lib(root.path());
        let songs = [(
            Place::at(&library, Path::new("Unsorted/Old/sub/x.mp3")),
            Format::Mp3,
        )];
        write(root.path(), "Old.m3u8", "Old", &songs)?;
        assert_eq!(
            std::fs::read_to_string(root.path().join("Old.m3u8"))?,
            "#EXTM3U\n#PLAYLIST:Old\nUnsorted/Old/sub/x.mp3\n"
        );
        Ok(())
    }
}
