//! One sync to a player or a folder (F10), from plan to clean-up.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use sdl_core::format::existing_format;
use sdl_core::landing::{self, Landed, Landing};
use sdl_core::place::device_music_dir;
use sdl_core::{DestinationChoice, Device, Format, Place, PlanSummary, Preset, SongId};
use sdl_library::converter::{Converted, convert_file, output_size};
use sdl_library::{LibraryError, playlists};

use crate::DevicesError;
use crate::eject::clean_up;
use crate::paths::{existing_in_any_format, has_dot_name};
use crate::volumes::{Presence, presence};

/// Where a sync goes.
#[derive(Debug, Clone)]
pub enum Target {
    /// A mounted player: files go under its `Music` folder.
    Player(Device),
    /// A folder: files go straight into it.
    Folder(PathBuf),
}

/// One song to send: its ID, its file in the library, and that file's path under the library
/// folder, which is also its path at the destination.
#[derive(Debug, Clone)]
pub struct SendSong {
    /// The song's ID.
    pub id: SongId,
    /// The song's file in the library.
    pub file: PathBuf,
    /// The file's path under the library folder, extension included.
    pub relative: PathBuf,
}

/// A playlist to write at the destination: its name, its file name, and its songs in order.
#[derive(Debug, Clone)]
pub struct SendPlaylist {
    /// The name shown on the `#PLAYLIST:` line.
    pub name: String,
    /// The playlist file's name, as the library names it.
    pub file: String,
    /// The playlist's songs, in order.
    pub songs: Vec<Place>,
}

/// What finishing a sync did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Finished {
    /// The playlist files written.
    pub playlists: Vec<String>,
    /// What went wrong, in plain words; none of it changes the sync's result.
    pub notices: Vec<String>,
}

/// One file the sync writes.
#[derive(Debug, Clone)]
pub struct SyncFile {
    song: SongId,
    source: PathBuf,
    destination: PathBuf,
}

impl SyncFile {
    /// The song this file is.
    #[must_use]
    pub const fn song(&self) -> &SongId {
        &self.song
    }

    /// Where the file is read from.
    #[must_use]
    pub fn source(&self) -> &Path {
        &self.source
    }

    /// Where the file is written.
    #[must_use]
    pub fn destination(&self) -> &Path {
        &self.destination
    }
}

/// One sync to a destination, from plan to clean-up.
#[derive(Debug)]
pub struct DestinationSync {
    files: Vec<SyncFile>,
    already_there: Vec<SongId>,
    summary: PlanSummary,
    preset: Option<Preset>,
    /// Where files, and the playlists beside them, go.
    root: PathBuf,
    playlists: Vec<SendPlaylist>,
    /// The player this sync goes to, when it goes to one.
    player: Option<Device>,
    /// Folders below this one are the sync's to make: the player's root, or the folder itself.
    base: PathBuf,
    /// The files this sync wrote and the folders it made.
    written: Arc<Mutex<Vec<PathBuf>>>,
}

/// How writing one file ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WriteOutcome {
    /// The file is at its place.
    Written,
    /// A song with that name was already there, in some format; nothing was replaced.
    AlreadyThere,
    /// The destination has no room for the file.
    Full,
    /// The file could not be written, for this reason.
    Failed(String),
}

impl DestinationSync {
    /// The files to write, in the order given, as a queue for the stage loop.
    #[must_use]
    pub fn files(&self) -> &[SyncFile] {
        &self.files
    }

    /// The songs that are already at the destination, in any format.
    #[must_use]
    pub fn already_there(&self) -> &[SongId] {
        &self.already_there
    }

    /// Write one file: copied to a `.part` name beside its place and renamed into place, or
    /// converted first when a format is chosen and the file is not already in it. Nothing is ever
    /// replaced. Remembers what it wrote.
    pub async fn write(&self, file: &SyncFile) -> WriteOutcome {
        let destination = &file.destination;
        let (folder, base) = (
            destination.parent().unwrap_or(&self.base).to_path_buf(),
            self.base.clone(),
        );
        let (checked, written) = (destination.clone(), Arc::clone(&self.written));
        // The checks and the folders are file work: off the async task, and recorded on the
        // thread itself so they land even when the caller drops this future.
        let prepared =
            tokio::task::spawn_blocking(move || -> Result<Option<WriteOutcome>, WriteOutcome> {
                match existing_in_any_format(&checked) {
                    Ok(None) => {}
                    Ok(Some(_)) => return Ok(Some(WriteOutcome::AlreadyThere)),
                    Err(DevicesError::Io { source, .. }) => return Err(failed(&source)),
                    Err(other) => return Err(WriteOutcome::Failed(other.to_string())),
                }
                let made = missing_folders(&folder, &base);
                std::fs::create_dir_all(&folder).map_err(|source| failed(&source))?;
                written
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .extend(made);
                Ok(None)
            })
            .await;
        match prepared {
            Ok(Ok(None)) => {}
            Ok(Ok(Some(outcome)) | Err(outcome)) => return outcome,
            Err(error) => return WriteOutcome::Failed(error.to_string()),
        }
        match self.preset {
            Some(preset) if !preset.format.holds(&file.source) => {
                match convert_file(&file.source, destination, preset).await {
                    Ok(Converted::Written) => {
                        self.record([destination.clone()]);
                        WriteOutcome::Written
                    }
                    Ok(Converted::Existed) => WriteOutcome::AlreadyThere,
                    Err(LibraryError::Full { .. }) => WriteOutcome::Full,
                    Err(LibraryError::Io { source, .. }) => failed(&source),
                    Err(other) => WriteOutcome::Failed(other.to_string()),
                }
            }
            _ => self.copy(file).await,
        }
    }

    async fn copy(&self, file: &SyncFile) -> WriteOutcome {
        let (source, destination) = (file.source.clone(), file.destination.clone());
        let written = Arc::clone(&self.written);
        // Recorded on the thread itself: it lands even when the caller drops this future.
        let copied = tokio::task::spawn_blocking(move || {
            let landed = copy_in(&source, &destination);
            if matches!(landed, Ok(Landed::Written)) {
                written
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push(destination);
            }
            landed
        })
        .await;
        match copied {
            Ok(Ok(Landed::Written)) => WriteOutcome::Written,
            Ok(Ok(Landed::Existed)) => WriteOutcome::AlreadyThere,
            Ok(Err(source)) => failed(&source),
            Err(error) => WriteOutcome::Failed(error.to_string()),
        }
    }

    fn record(&self, paths: impl IntoIterator<Item = PathBuf>) {
        self.written
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .extend(paths);
    }

    /// Finish the sync: write each ticked playlist at the destination's root, listing only the
    /// songs present there with the extension each has there; then clean up a player that is
    /// still mounted.
    pub async fn finish(&self) -> Finished {
        let volume = match &self.player {
            Some(device) => presence(device).await,
            None => Ok(Presence::NotAVolume),
        };
        let finishing = self.finishing();
        tokio::task::spawn_blocking(move || finishing.run(volume))
            .await
            .unwrap_or_else(|error| Finished {
                notices: vec![error.to_string()],
                ..Finished::default()
            })
    }

    /// [`DestinationSync::finish`], given what is at the player's mount point now.
    #[cfg(test)]
    pub(crate) fn finish_with(&self, volume: Result<Presence, DevicesError>) -> Finished {
        self.finishing().run(volume)
    }

    /// What the finish needs, owned so it can run on a blocking thread.
    fn finishing(&self) -> Finishing {
        Finishing {
            root: self.root.clone(),
            base: self.base.clone(),
            playlists: self.playlists.clone(),
            is_player: self.player.is_some(),
            written: Arc::clone(&self.written),
        }
    }

    /// The plan's summary, with the reason it cannot start when it cannot.
    #[must_use]
    pub const fn summary(&self) -> &PlanSummary {
        &self.summary
    }
}

/// The end of a sync, owned: its playlists and the clean-up of a player.
struct Finishing {
    root: PathBuf,
    base: PathBuf,
    playlists: Vec<SendPlaylist>,
    is_player: bool,
    written: Arc<Mutex<Vec<PathBuf>>>,
}

impl Finishing {
    /// Write each ticked playlist at the destination's root, listing only the songs present there
    /// with the extension each has there; then clean up a player that is still mounted.
    fn run(&self, volume: Result<Presence, DevicesError>) -> Finished {
        let mut finished = Finished::default();
        for playlist in &self.playlists {
            let mut songs = Vec::new();
            for place in &playlist.songs {
                match existing_format(&self.root.join(place.relative(Format::Opus))) {
                    Ok(Some(format)) => songs.push((place.clone(), format)),
                    Ok(None) => {}
                    Err(error) => finished.notices.push(error.to_string()),
                }
            }
            match playlists::write(&self.root, &playlist.file, &playlist.name, &songs) {
                Ok(()) => {
                    self.record(self.root.join(&playlist.file));
                    finished.playlists.push(playlist.file.clone());
                }
                Err(error) => finished.notices.push(error.to_string()),
            }
        }
        if self.is_player {
            match volume {
                Ok(Presence::Same) => {
                    let written = self
                        .written
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .clone();
                    if let Err(error) = clean_up(&self.base, &written) {
                        finished.notices.push(error.to_string());
                    }
                }
                Ok(_) => {}
                Err(error) => finished.notices.push(error.to_string()),
            }
        }
        finished
    }

    fn record(&self, path: PathBuf) {
        self.written
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(path);
    }
}

/// The folders from `folder` up to (not including) `root` that do not exist yet, so a sync can tell
/// which folders it made. Empty outside `root`.
fn missing_folders(folder: &Path, root: &Path) -> Vec<PathBuf> {
    folder
        .ancestors()
        .take_while(|dir| *dir != root && dir.starts_with(root))
        .take_while(|dir| !dir.exists())
        .map(Path::to_path_buf)
        .collect()
}

/// Copy `source` to a new `.part` file beside `destination` (data only), then put it in place.
/// The part is removed on every way out.
fn copy_in(source: &Path, destination: &Path) -> std::io::Result<Landed> {
    let mut part = landing::part_beside(destination)?;
    std::io::copy(&mut std::fs::File::open(source)?, part.as_file_mut())?;
    landing::land(part.into_temp_path(), destination, Landing::Destination)
}

/// A file failed with `source`: the destination is full, or this is the file's own problem.
fn failed(source: &std::io::Error) -> WriteOutcome {
    if matches!(
        source.kind(),
        ErrorKind::StorageFull | ErrorKind::QuotaExceeded
    ) {
        WriteOutcome::Full
    } else {
        WriteOutcome::Failed(source.to_string())
    }
}

/// Plan a sync of `songs` to `target`: each song goes to `<folder>/<its relative path>`, or to
/// `<player>/Music/<its relative path>`.
///
/// A folder inside `music_root`, or nothing to write, makes a plan that cannot start: its summary
/// carries the reason.
///
/// A song whose path has a name that starts with a dot is never planned.
///
/// The summary counts the files to write, their size (exact for copies, duration times the
/// preset's bitrate for conversions), the songs already there in any format, and the free space of
/// a player. Reads the files, so call it on a blocking thread.
///
/// # Errors
/// A file or folder that cannot be read.
pub fn plan(
    target: Target,
    songs: Vec<SendSong>,
    playlists: Vec<SendPlaylist>,
    music_root: &Path,
    choice: &DestinationChoice,
) -> Result<DestinationSync, DevicesError> {
    let root = match &target {
        Target::Player(device) => device_music_dir(&device.mount_point),
        Target::Folder(folder) => folder.clone(),
    };
    let preset = choice.preset();
    let (mut files, mut already_there) = (Vec::new(), Vec::new());
    let (mut bytes, mut estimated) = (0_u64, false);
    let mut missing = 0_usize;
    for song in songs {
        if has_dot_name(&song.relative) {
            continue;
        }
        let relative = match preset {
            Some(preset) if !preset.format.holds(&song.file) => {
                song.relative.with_extension(preset.format.extension())
            }
            _ => song.relative,
        };
        let destination = root.join(relative);
        if existing_in_any_format(&destination)?.is_some() {
            already_there.push(song.id);
            continue;
        }
        let size = match output_size(&song.file, preset) {
            Ok(size) => size,
            Err(LibraryError::Io { source, .. }) if source.kind() == ErrorKind::NotFound => {
                missing = missing.saturating_add(1);
                continue;
            }
            Err(error) => return Err(error.into()),
        };
        bytes = bytes.saturating_add(size.bytes);
        estimated |= size.estimated;
        files.push(SyncFile {
            song: song.id,
            source: song.file,
            destination,
        });
    }
    let refusal = match &target {
        Target::Folder(folder) if folder.starts_with(music_root) => {
            Some("That folder is inside your music folder. Choose another folder.".to_owned())
        }
        _ if files.is_empty() && playlists.is_empty() => {
            Some("Nothing to copy: no chosen song needs writing here.".to_owned())
        }
        _ => None,
    };
    let summary = PlanSummary {
        files: files.len(),
        bytes,
        estimated,
        already: already_there.len(),
        missing,
        free_bytes: match &target {
            Target::Player(device) => Some(device.free_bytes),
            Target::Folder(_) => None,
        },
        refusal,
    };
    Ok(DestinationSync {
        files,
        already_there,
        summary,
        preset,
        base: match &target {
            Target::Player(device) => device.mount_point.clone(),
            Target::Folder(_) => root.clone(),
        },
        root,
        playlists,
        player: match target {
            Target::Player(device) => Some(device),
            Target::Folder(_) => None,
        },
        written: Arc::default(),
    })
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use sdl_core::{DestinationChoice, Device, Place, SongId};

    use super::*;
    use crate::testing::{off_the_async_task, put};
    use crate::volumes::Presence;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    fn song(
        id: &str,
        library: &std::path::Path,
        relative: &str,
    ) -> Result<SendSong, std::io::Error> {
        let file = library.join(relative);
        put(&file, b"audio")?;
        Ok(SendSong {
            id: SongId(id.into()),
            file,
            relative: PathBuf::from(relative),
        })
    }

    fn player(mount: &std::path::Path) -> Device {
        Device {
            name: "SNOWSKY".into(),
            mount_point: mount.to_path_buf(),
            volume_uuid: None,
            free_bytes: 1_000_000,
            size_bytes: None,
            disk_image: false,
            not_mounted: None,
        }
    }

    #[test]
    fn a_song_goes_to_the_same_path_in_a_folder_and_under_music_on_a_player() -> TestResult {
        let library = tempfile::tempdir()?;
        let music_root = tempfile::tempdir()?;
        let folder = tempfile::tempdir()?;
        let mount = tempfile::tempdir()?;
        let songs = || -> Result<Vec<SendSong>, std::io::Error> {
            Ok(vec![song("s1", library.path(), "Artist/Album/One.opus")?])
        };
        let to_folder = plan(
            Target::Folder(folder.path().to_path_buf()),
            songs()?,
            Vec::new(),
            music_root.path(),
            &DestinationChoice::default(),
        )?;
        let destinations: Vec<PathBuf> = to_folder
            .files()
            .iter()
            .map(|file| file.destination().to_path_buf())
            .collect();
        assert_eq!(destinations, [folder.path().join("Artist/Album/One.opus")]);
        let to_player = plan(
            Target::Player(player(mount.path())),
            songs()?,
            Vec::new(),
            music_root.path(),
            &DestinationChoice::default(),
        )?;
        let destinations: Vec<PathBuf> = to_player
            .files()
            .iter()
            .map(|file| file.destination().to_path_buf())
            .collect();
        assert_eq!(
            destinations,
            [mount.path().join("Music/Artist/Album/One.opus")]
        );
        Ok(())
    }

    #[test]
    fn a_folder_inside_the_music_folder_or_nothing_to_write_is_refused_in_plain_words() -> TestResult
    {
        let library = tempfile::tempdir()?;
        let music_root = tempfile::tempdir()?;
        let outside = tempfile::tempdir()?;
        let one = || song("s1", library.path(), "Artist/Album/One.opus");
        let inside = plan(
            Target::Folder(music_root.path().join("Converted")),
            vec![one()?],
            Vec::new(),
            music_root.path(),
            &DestinationChoice::default(),
        )?;
        assert_eq!(
            inside.summary().refusal.as_deref(),
            Some("That folder is inside your music folder. Choose another folder.")
        );
        assert!(!inside.summary().can_start());
        let empty = plan(
            Target::Folder(outside.path().to_path_buf()),
            Vec::new(),
            Vec::new(),
            music_root.path(),
            &DestinationChoice::default(),
        )?;
        assert_eq!(
            empty.summary().refusal.as_deref(),
            Some("Nothing to copy: no chosen song needs writing here.")
        );
        assert!(!empty.summary().can_start());
        let fine = plan(
            Target::Folder(outside.path().to_path_buf()),
            vec![one()?],
            Vec::new(),
            music_root.path(),
            &DestinationChoice::default(),
        )?;
        assert_eq!(fine.summary().refusal, None);
        assert!(fine.summary().can_start());
        Ok(())
    }

    #[test]
    fn the_summary_counts_files_exact_and_estimated_sizes_what_is_there_and_free_space()
    -> TestResult {
        use sdl_core::Format;
        let library = tempfile::tempdir()?;
        let music_root = tempfile::tempdir()?;
        let mount = tempfile::tempdir()?;
        let copy = song("copy", library.path(), "A/Al/copy.mp3")?;
        put(&copy.file, &[0_u8; 77])?;
        let convert = SendSong {
            id: SongId("convert".into()),
            file: library.path().join("A/Al/convert.opus"),
            relative: PathBuf::from("A/Al/convert.opus"),
        };
        sdl_library::testkit::make_audio(&convert.file, 10)?;
        let there = song("there", library.path(), "A/Al/there.opus")?;
        put(&mount.path().join("Music/A/Al/there.m4a"), b"x")?;
        let choice = DestinationChoice {
            format: Some(Format::Mp3),
            ..DestinationChoice::default()
        };
        let planned = plan(
            Target::Player(player(mount.path())),
            vec![copy, convert, there],
            Vec::new(),
            music_root.path(),
            &choice,
        )?;
        let summary = planned.summary();
        assert_eq!((summary.files, summary.already), (2, 1));
        // 77 bytes copied as they are, and 10 s of MP3 at 190 kbps: 10 * 190 * 125.
        assert_eq!(summary.bytes, 77 + 237_500);
        assert!(summary.estimated);
        assert_eq!(summary.free_bytes, Some(1_000_000));
        assert_eq!(planned.already_there(), [SongId("there".into())]);
        let destinations: Vec<PathBuf> = planned
            .files()
            .iter()
            .map(|file| file.destination().to_path_buf())
            .collect();
        assert_eq!(
            destinations,
            [
                mount.path().join("Music/A/Al/copy.mp3"),
                mount.path().join("Music/A/Al/convert.mp3"),
            ]
        );
        let folder = plan(
            Target::Folder(mount.path().join("out")),
            vec![song("one", library.path(), "B/Bl/one.opus")?],
            Vec::new(),
            music_root.path(),
            &DestinationChoice::default(),
        )?;
        assert_eq!(folder.summary().bytes, 5);
        assert!(!folder.summary().estimated);
        assert_eq!(folder.summary().free_bytes, None);
        Ok(())
    }

    #[test]
    fn a_chosen_song_whose_library_file_is_gone_is_left_out_and_counted() -> TestResult {
        let library = tempfile::tempdir()?;
        let music_root = tempfile::tempdir()?;
        let out = tempfile::tempdir()?;
        let one = song("one", library.path(), "A/Al/one.mp3")?;
        let two = song("two", library.path(), "A/Al/two.mp3")?;
        let gone = song("gone", library.path(), "A/Al/gone.mp3")?;
        let gone_but_there = song("kept", library.path(), "A/Al/kept.mp3")?;
        put(&out.path().join("A/Al/kept.mp3"), b"x")?;
        std::fs::remove_file(&gone.file)?;
        std::fs::remove_file(&gone_but_there.file)?;
        let planned = plan(
            Target::Folder(out.path().to_path_buf()),
            vec![one, gone, two, gone_but_there],
            Vec::new(),
            music_root.path(),
            &DestinationChoice::default(),
        )?;
        let summary = planned.summary();
        assert_eq!((summary.files, summary.missing, summary.already), (2, 1, 1));
        let queued: Vec<&SongId> = planned.files().iter().map(SyncFile::song).collect();
        assert_eq!(queued, [&SongId("one".into()), &SongId("two".into())]);
        assert_eq!(planned.already_there(), [SongId("kept".into())]);
        Ok(())
    }

    #[tokio::test]
    async fn one_file_is_copied_or_converted_into_place_and_never_replaces() -> TestResult {
        use sdl_core::Format;
        let library = tempfile::tempdir()?;
        let music_root = tempfile::tempdir()?;
        let out = tempfile::tempdir()?;
        let copy = song("copy", library.path(), "A/Al/copy.mp3")?;
        let convert = SendSong {
            id: SongId("convert".into()),
            file: library.path().join("A/Al/convert.opus"),
            relative: PathBuf::from("A/Al/convert.opus"),
        };
        sdl_library::testkit::make_audio(&convert.file, 2)?;
        let taken = song("taken", library.path(), "A/Al/taken.mp3")?;
        let missing = song("missing", library.path(), "A/Al/missing.mp3")?;
        let choice = DestinationChoice {
            format: Some(Format::Mp3),
            ..DestinationChoice::default()
        };
        let planned = plan(
            Target::Folder(out.path().to_path_buf()),
            vec![copy, convert, taken, missing.clone()],
            Vec::new(),
            music_root.path(),
            &choice,
        )?;
        // Taken between the plan and the write, in another format.
        put(&out.path().join("A/Al/taken.m4a"), b"theirs")?;
        std::fs::remove_file(&missing.file)?;
        let mut outcomes = Vec::new();
        for file in planned.files() {
            outcomes.push(planned.write(file).await);
        }
        assert_eq!(outcomes[0], WriteOutcome::Written);
        assert_eq!(outcomes[1], WriteOutcome::Written);
        assert_eq!(outcomes[2], WriteOutcome::AlreadyThere);
        assert!(
            matches!(&outcomes[3], WriteOutcome::Failed(reason) if reason.contains("No such file")),
            "{:?}",
            outcomes[3]
        );
        assert_eq!(std::fs::read(out.path().join("A/Al/copy.mp3"))?, b"audio");
        assert!(std::fs::metadata(out.path().join("A/Al/convert.mp3"))?.len() > 0);
        assert!(!out.path().join("A/Al/taken.mp3").exists());
        let mut names: Vec<String> = std::fs::read_dir(out.path().join("A/Al"))?
            .map(|entry| entry.map(|entry| entry.file_name().to_string_lossy().into_owned()))
            .collect::<Result<_, _>>()?;
        names.sort();
        assert_eq!(names, ["convert.mp3", "copy.mp3", "taken.m4a"]);
        Ok(())
    }

    #[tokio::test]
    async fn finishing_writes_each_ticked_playlist_listing_only_the_songs_there_with_their_extension()
    -> TestResult {
        let library = tempfile::tempdir()?;
        let music_root = tempfile::tempdir()?;
        let folder = tempfile::tempdir()?;
        let mount = tempfile::tempdir()?;
        let lib = sdl_core::Library::at("Me", library.path(), true);
        let place = |stem: &str| Place::new(&lib, "A", Some("Al"), stem, "id");
        let mix = || SendPlaylist {
            name: "Mix".into(),
            file: "Mix.m3u8".into(),
            songs: vec![place("one"), place("two"), place("three")],
        };
        for destination in [folder.path(), mount.path()] {
            put(&destination.join("Music/A/Al/one.opus"), b"x")?;
            put(&destination.join("A/Al/one.opus"), b"x")?;
            put(&destination.join("Music/A/Al/two.m4a"), b"x")?;
            put(&destination.join("A/Al/two.m4a"), b"x")?;
        }
        let to_folder = plan(
            Target::Folder(folder.path().to_path_buf()),
            Vec::new(),
            vec![mix()],
            music_root.path(),
            &DestinationChoice::default(),
        )?;
        assert_eq!(
            to_folder.summary().refusal,
            None,
            "a playlist is something to write"
        );
        let finished = to_folder.finish().await;
        assert_eq!(finished.playlists, ["Mix.m3u8"]);
        assert_eq!(finished.notices, Vec::<String>::new());
        assert_eq!(
            std::fs::read_to_string(folder.path().join("Mix.m3u8"))?,
            "#EXTM3U\n#PLAYLIST:Mix\nA/Al/one.opus\nA/Al/two.m4a\n"
        );
        let to_player = plan(
            Target::Player(player(mount.path())),
            Vec::new(),
            vec![mix()],
            music_root.path(),
            &DestinationChoice::default(),
        )?;
        assert_eq!(to_player.finish().await.playlists, ["Mix.m3u8"]);
        assert_eq!(
            std::fs::read_to_string(mount.path().join("Music/Mix.m3u8"))?,
            "#EXTM3U\n#PLAYLIST:Mix\nA/Al/one.opus\nA/Al/two.m4a\n"
        );
        Ok(())
    }

    #[tokio::test]
    async fn finishing_a_player_removes_what_the_spec_names_and_a_folder_gets_no_clean_up()
    -> TestResult {
        let library = tempfile::tempdir()?;
        let music_root = tempfile::tempdir()?;
        let mount = tempfile::tempdir()?;
        let folder = tempfile::tempdir()?;
        let signature = [0x00, 0x05, 0x16, 0x07, b'r', b'e', b's', b't'];
        let planned = plan(
            Target::Player(player(mount.path())),
            vec![song("one", library.path(), "Artist/Album/One.opus")?],
            Vec::new(),
            music_root.path(),
            &DestinationChoice::default(),
        )?;
        for file in planned.files() {
            assert_eq!(planned.write(file).await, WriteOutcome::Written);
        }
        let music = mount.path().join("Music");
        // macOS leaves a `._` file beside what this sync wrote: beside the file, and beside the
        // folders the sync made.
        put(&music.join("Artist/Album/._One.opus"), &signature)?;
        put(&music.join("Artist/._Album"), &signature)?;
        // Beside what it did not write, or not a real AppleDouble file: stays.
        put(&music.join("Artist/Album/Old.opus"), b"x")?;
        put(&music.join("Artist/Album/._Old.opus"), &signature)?;
        put(&music.join("Artist/Album/._NotOurs.opus"), b"x")?;
        put(&music.join("Artist/Album/NotOurs.opus"), b"x")?;
        for name in [
            ".Spotlight-V100",
            ".Trashes",
            ".fseventsd",
            ".TemporaryItems",
        ] {
            put(&mount.path().join(name).join("inside"), b"x")?;
        }
        put(&music.join("Artist/.DS_Store"), b"x")?;
        put(&mount.path().join(".diskos/keep"), b"x")?;
        planned.finish_with(Ok(Presence::Same));
        let gone = |relative: &str| !mount.path().join(relative).exists();
        for name in [
            ".Spotlight-V100",
            ".Trashes",
            ".fseventsd",
            ".TemporaryItems",
        ] {
            assert!(gone(name), "{name}");
        }
        assert!(gone("Music/Artist/.DS_Store"));
        assert!(gone("Music/Artist/Album/._One.opus"));
        assert!(gone("Music/Artist/._Album"));
        assert!(!gone("Music/Artist/Album/One.opus"));
        assert!(!gone("Music/Artist/Album/._Old.opus"));
        assert!(!gone("Music/Artist/Album/._NotOurs.opus"));
        assert!(!gone(".diskos/keep"));
        let to_folder = plan(
            Target::Folder(folder.path().to_path_buf()),
            vec![song("two", library.path(), "B/Bl/Two.opus")?],
            Vec::new(),
            music_root.path(),
            &DestinationChoice::default(),
        )?;
        put(&folder.path().join(".DS_Store"), b"x")?;
        put(&folder.path().join(".Trashes/x"), b"x")?;
        to_folder.finish().await;
        assert!(folder.path().join(".DS_Store").exists());
        assert!(folder.path().join(".Trashes/x").exists());
        Ok(())
    }

    #[tokio::test]
    async fn clean_up_and_eject_do_nothing_unless_the_volume_there_is_still_that_player()
    -> TestResult {
        let library = tempfile::tempdir()?;
        let music_root = tempfile::tempdir()?;
        let mount = tempfile::tempdir()?;
        let device = player(mount.path());
        let planned = plan(
            Target::Player(device.clone()),
            vec![song("one", library.path(), "Artist/Album/One.opus")?],
            Vec::new(),
            music_root.path(),
            &DestinationChoice::default(),
        )?;
        put(&mount.path().join(".Trashes/inside"), b"x")?;
        // Another volume is there, or none: nothing is touched.
        planned.finish_with(Ok(Presence::Other));
        planned.finish_with(Ok(Presence::NotAVolume));
        // A plain folder is no volume, so the real question answers "none".
        planned.finish().await;
        assert!(mount.path().join(".Trashes/inside").exists());
        crate::eject(&device).await?;
        assert!(mount.path().join(".Trashes/inside").exists());
        Ok(())
    }

    #[test]
    fn a_song_with_a_dot_name_in_its_path_is_never_planned() -> TestResult {
        let library = tempfile::tempdir()?;
        let music_root = tempfile::tempdir()?;
        let folder = tempfile::tempdir()?;
        let songs = vec![
            song("ok", library.path(), "A/Al/ok.opus")?,
            song("hidden", library.path(), "A/.hidden/x.opus")?,
            song("junk", library.path(), "A/Al/._junk.opus")?,
        ];
        let planned = plan(
            Target::Folder(folder.path().to_path_buf()),
            songs,
            Vec::new(),
            music_root.path(),
            &DestinationChoice::default(),
        )?;
        let destinations: Vec<PathBuf> = planned
            .files()
            .iter()
            .map(|file| file.destination().to_path_buf())
            .collect();
        assert_eq!(destinations, [folder.path().join("A/Al/ok.opus")]);
        assert_eq!(planned.summary().files, 1);
        Ok(())
    }

    #[test]
    fn finishing_and_writing_do_their_file_work_off_the_async_task() -> TestResult {
        let library = tempfile::tempdir()?;
        let music_root = tempfile::tempdir()?;
        let out = tempfile::tempdir()?;
        let lib = sdl_core::Library::at("Me", library.path(), true);
        put(&out.path().join("A/Al/one.opus"), b"x")?;
        let mix = SendPlaylist {
            name: "Mix".into(),
            file: "Mix.m3u8".into(),
            songs: vec![Place::new(&lib, "A", Some("Al"), "one", "id")],
        };
        let finishing = plan(
            Target::Folder(out.path().to_path_buf()),
            Vec::new(),
            vec![mix],
            music_root.path(),
            &DestinationChoice::default(),
        )?;
        let mix_file = out.path().join("Mix.m3u8");
        let finished = off_the_async_task(
            || finishing.finish(),
            || {
                assert!(
                    !mix_file.exists(),
                    "the playlist was written on the async task"
                );
            },
        )?;
        assert_eq!(finished.playlists, ["Mix.m3u8"]);
        assert!(mix_file.exists());
        let writing = plan(
            Target::Folder(out.path().to_path_buf()),
            vec![song("two", library.path(), "B/Bl/two.opus")?],
            Vec::new(),
            music_root.path(),
            &DestinationChoice::default(),
        )?;
        let folder = out.path().join("B/Bl");
        let file = writing.files().first().ok_or("a file to write")?;
        let outcome = off_the_async_task(
            || writing.write(file),
            || assert!(!folder.exists(), "the folder was made on the async task"),
        )?;
        assert_eq!(outcome, WriteOutcome::Written);
        Ok(())
    }
}
