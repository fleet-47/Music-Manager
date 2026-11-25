//! Fetch (F3): one song's audio as a finished temp file, with the `yt-dlp` binary.
//!
//! Each fetch has its own temp folder from the scratch area ([`sdl_core::ScratchFolder`], H7), on
//! the library's volume so landing the file is a rename. The folder is removed when the
//! [`Fetched`] is dropped, on success, failure or cancel: the folder lives across the whole call, so
//! dropping the future (a stopped stage) removes it too.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use sdl_core::{Format, ScratchFolder};

use crate::YoutubeError;

/// What the file is named inside its temp folder; `%(ext)s` is filled in by `yt-dlp` with the
/// file's real type.
const FILE_TEMPLATE: &str = "audio.%(ext)s";

/// Which audio to ask for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Audio {
    /// The Opus stream when there is one, else the best stream. Nothing is re-encoded (F3).
    Opus,
    /// The best stream, whatever its codec: a link's own audio, chosen in review (F3).
    AsServed,
}

/// The `yt-dlp` arguments for one fetch (pure): `-f bestaudio[acodec=opus]/bestaudio -x
/// --no-playlist --no-progress -o <dir>/audio.%(ext)s -- <url>` for [`Audio::Opus`]; the same with
/// `-f bestaudio -x` for [`Audio::AsServed`]. Never `--audio-format`, so nothing is re-encoded.
fn args(audio: Audio, dir: &Path, url: &str) -> Vec<OsString> {
    let mut args: Vec<OsString> = match audio {
        Audio::Opus => ["-f", "bestaudio[acodec=opus]/bestaudio", "-x"]
            .map(OsString::from)
            .to_vec(),
        Audio::AsServed => ["-f", "bestaudio", "-x"].map(OsString::from).to_vec(),
    };
    args.extend(["--no-playlist", "--no-progress", "-o"].map(OsString::from));
    args.push(dir.join(FILE_TEMPLATE).into_os_string());
    args.push(OsString::from("--"));
    args.push(OsString::from(url));
    args
}

/// One finished fetch: the single audio file `yt-dlp` left in its own temp folder.
///
/// Invariant: `file()` exists while this value lives; dropping the value removes the folder and
/// the file with it, so a file that is to be kept must be moved out first.
#[derive(Debug)]
pub struct Fetched {
    file: PathBuf,
    _folder: ScratchFolder,
}

impl Fetched {
    /// The audio file. Its extension is its real type.
    #[must_use]
    pub fn file(&self) -> &Path {
        &self.file
    }

    /// The file's real type when it is one the library holds (Opus, MP3 or M4A), which enters as
    /// it is; `None` for any other type, which the caller converts to Opus (F9).
    #[must_use]
    pub fn format(&self) -> Option<Format> {
        Format::of(&self.file)
    }
}

/// Fetch `url` (a match's `https://music.youtube.com/watch?v=<id>` address, a `music.youtube.com`
/// item, or a link's own address) into a new temp folder under `music_root`'s scratch area, as
/// Opus or as served.
///
/// # Errors
/// [`YoutubeError::YtDlpNotFound`] ("yt-dlp was not found on PATH"); [`YoutubeError::YtDlp`] with
/// the last `ERROR:` line of its stderr; [`YoutubeError::Io`] when the temp folder could not be
/// made or read.
pub async fn fetch(url: &str, audio: Audio, music_root: &Path) -> Result<Fetched, YoutubeError> {
    fetch_with(crate::ytdlp, url, audio, music_root).await
}

/// [`fetch`] over any way of running `yt-dlp`.
async fn fetch_with<F, Fut>(
    run: F,
    url: &str,
    audio: Audio,
    music_root: &Path,
) -> Result<Fetched, YoutubeError>
where
    F: Fn(Vec<OsString>) -> Fut,
    Fut: Future<Output = Result<Vec<u8>, YoutubeError>>,
{
    let folder = ScratchFolder::new(music_root)?;
    run(args(audio, folder.path(), url)).await?;
    finish(folder)
}

/// The single file `yt-dlp` left in `folder`, keeping the folder alive with it.
fn finish(folder: ScratchFolder) -> Result<Fetched, YoutubeError> {
    let mut files = Vec::new();
    for entry in std::fs::read_dir(folder.path())? {
        let entry = entry?;
        if entry.file_type()?.is_file() {
            files.push(entry.path());
        }
    }
    match files.len() {
        1 => {
            let file = files.swap_remove(0);
            Ok(Fetched {
                file,
                _folder: folder,
            })
        }
        0 => Err(YoutubeError::YtDlp(
            "it finished but left no audio file".to_owned(),
        )),
        _ => Err(YoutubeError::YtDlp(
            "it left more than one file, so the audio could not be told apart".to_owned(),
        )),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    /// A stand-in for `yt-dlp`: writes `audio.opus` where `-o` says and remembers its arguments.
    #[derive(Clone, Default)]
    struct Fake {
        commands: Arc<Mutex<Vec<Vec<String>>>>,
    }

    impl Fake {
        fn run(
            &self,
            args: &[OsString],
        ) -> impl Future<Output = Result<Vec<u8>, YoutubeError>> + use<> {
            let words: Vec<String> = args
                .iter()
                .map(|arg| arg.to_string_lossy().into_owned())
                .collect();
            let written = words
                .iter()
                .position(|word| word == "-o")
                .and_then(|at| words.get(at.saturating_add(1)))
                .map(|template| template.replace("%(ext)s", "opus"))
                .ok_or_else(|| YoutubeError::YtDlp("no -o".to_owned()))
                .and_then(|file| std::fs::write(file, b"x").map_err(YoutubeError::from));
            if let Ok(mut commands) = self.commands.lock() {
                commands.push(words);
            }
            async move { written.map(|()| Vec::new()) }
        }

        fn commands(&self) -> Vec<Vec<String>> {
            self.commands.lock().map(|c| c.clone()).unwrap_or_default()
        }
    }

    fn words(list: &[&str]) -> Vec<String> {
        list.iter().map(|word| (*word).to_owned()).collect()
    }

    #[tokio::test]
    async fn one_call_fetches_as_opus_or_as_served_into_a_scratch_folder() -> TestResult {
        let root = tempfile::tempdir()?;
        let url = "https://music.youtube.com/watch?v=abc";
        let fake = Fake::default();
        let run = fake.clone();
        let opus = fetch_with(move |args| run.run(&args), url, Audio::Opus, root.path()).await?;
        let folder = opus.file().parent().ok_or("no folder")?.to_owned();
        assert_eq!(
            folder.parent(),
            Some(root.path().join(".sdl-tmp").as_path())
        );
        assert_eq!(opus.format(), Some(Format::Opus));
        let run = fake.clone();
        let served = fetch_with(
            move |args| run.run(&args),
            url,
            Audio::AsServed,
            root.path(),
        )
        .await?;
        let served_folder = served.file().parent().ok_or("no folder")?.to_owned();
        assert_eq!(
            fake.commands(),
            [
                words(&[
                    "-f",
                    "bestaudio[acodec=opus]/bestaudio",
                    "-x",
                    "--no-playlist",
                    "--no-progress",
                    "-o",
                    &format!("{}/audio.%(ext)s", folder.display()),
                    "--",
                    url,
                ]),
                words(&[
                    "-f",
                    "bestaudio",
                    "-x",
                    "--no-playlist",
                    "--no-progress",
                    "-o",
                    &format!("{}/audio.%(ext)s", served_folder.display()),
                    "--",
                    url,
                ]),
            ]
        );
        drop(opus);
        assert!(!folder.exists(), "dropping the fetch removes its folder");
        drop(served);
        assert!(!root.path().join(".sdl-tmp").exists());
        Ok(())
    }

    #[test]
    fn a_url_that_looks_like_a_flag_stays_after_the_separator() {
        let args: Vec<String> = args(Audio::Opus, Path::new("/d"), "--exec=bad")
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        let separator = args.iter().position(|a| a == "--");
        let url = args.iter().position(|a| a == "--exec=bad");
        assert!(separator < url);
    }

    #[test]
    fn no_file_or_two_files_is_a_plain_error() -> TestResult {
        let root = tempfile::tempdir()?;
        let empty = ScratchFolder::new(root.path())?;
        assert!(matches!(finish(empty), Err(YoutubeError::YtDlp(_))));
        let two = ScratchFolder::new(root.path())?;
        std::fs::write(two.path().join("a.opus"), b"x")?;
        std::fs::write(two.path().join("b.opus"), b"x")?;
        assert!(matches!(finish(two), Err(YoutubeError::YtDlp(_))));
        Ok(())
    }
}
