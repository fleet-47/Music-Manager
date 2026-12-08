//! Intake (F3): one claimed song in, its outcome out. It reads and writes no store.

use std::any::Any;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use futures::future::BoxFuture;
use sdl_core::landing::{self, Landed, Landing};
use sdl_core::{
    Claimed, Config, DownloadOutcome, ErrorInfo, Format, Library, MatchOutcome, Place, Preset,
    Route, ScratchFolder, WantedSong,
};
use sdl_library::converter::convert_file;
use sdl_library::tags::{self, Cover};
use sdl_youtube::{Audio, Matcher, YoutubeError};

use crate::failure;

/// An audio file got from outside, and what keeps it alive until it has landed.
pub(crate) struct Got {
    file: PathBuf,
    format: Option<Format>,
    _keep: Box<dyn Any + Send>,
}

impl Got {
    /// A file, its format when the library holds that kind, and whatever must live as long as the
    /// file does (its temp folder).
    pub(crate) fn new(file: PathBuf, format: Option<Format>, keep: impl Any + Send) -> Self {
        Self {
            file,
            format,
            _keep: Box::new(keep),
        }
    }
}

impl Got {
    /// The audio file.
    #[must_use]
    pub(crate) fn file(&self) -> &Path {
        &self.file
    }

    /// The file's format when the library holds that kind of file as it is.
    #[must_use]
    pub(crate) const fn format(&self) -> Option<Format> {
        self.format
    }
}

/// What intake asks of `YouTube`: match a song, fetch an address.
pub(crate) trait Fetching: Send + Sync + 'static {
    /// Finds the song on `YouTube` Music.
    fn find<'a>(&'a self, song: &'a WantedSong) -> BoxFuture<'a, MatchOutcome>;

    /// Fetches the audio at `url` into a temp folder under `music_root`.
    fn fetch<'a>(
        &'a self,
        url: &'a str,
        audio: Audio,
        music_root: &'a Path,
    ) -> BoxFuture<'a, Result<Got, YoutubeError>>;
}

/// The real `YouTube`: `innertube-rs` for matching, `yt-dlp` for fetching.
#[derive(Default)]
struct Live {
    matcher: tokio::sync::OnceCell<Matcher>,
}

impl Fetching for Live {
    fn find<'a>(&'a self, song: &'a WantedSong) -> BoxFuture<'a, MatchOutcome> {
        Box::pin(async move {
            match self.matcher.get_or_try_init(Matcher::new).await {
                Ok(matcher) => matcher.find(song).await,
                Err(error) => MatchOutcome::Failed(error.to_string()),
            }
        })
    }

    fn fetch<'a>(
        &'a self,
        url: &'a str,
        audio: Audio,
        music_root: &'a Path,
    ) -> BoxFuture<'a, Result<Got, YoutubeError>> {
        Box::pin(async move {
            let fetched = sdl_youtube::fetch(url, audio, music_root).await?;
            Ok(Got::new(
                fetched.file().to_path_buf(),
                fetched.format(),
                fetched,
            ))
        })
    }
}

/// Takes claimed songs into the library.
pub(crate) struct Intake {
    config: Config,
    fetching: Arc<dyn Fetching>,
}

impl Intake {
    /// Intake over the real `YouTube`.
    #[must_use]
    pub(crate) fn live(config: Config) -> Self {
        Self::new(config, Arc::new(Live::default()))
    }

    /// Intake over `fetching`.
    #[must_use]
    pub(crate) fn new(config: Config, fetching: Arc<dyn Fetching>) -> Self {
        Self { config, fetching }
    }

    /// Takes one song and answers how it ended.
    ///
    /// # Errors
    /// A failure that would repeat for every song stops the stage (a missing tool).
    pub(crate) async fn take(&self, claimed: &Claimed) -> Result<DownloadOutcome, ErrorInfo> {
        match self.attempt(claimed).await {
            Ok(outcome) => Ok(outcome),
            Err(Trouble::Song(reason)) => Ok(DownloadOutcome::Failed { reason }),
            Err(Trouble::Stage(info)) => Err(info),
        }
    }

    async fn attempt(&self, claimed: &Claimed) -> Result<DownloadOutcome, Trouble> {
        let library = Library::resolve(&self.config, &claimed.library);
        let place = Place::of(&library, &claimed.song);
        if let Some(format) = place.present().map_err(|error| trouble(&place, &error))? {
            return Ok(DownloadOutcome::Landed {
                path: place.path(format),
                format,
                has_cover: false,
            });
        }
        let elsewhere = {
            let (config, looking_for) = (self.config.clone(), place.clone());
            blocking(move || {
                let libraries = Library::list(&config)?;
                looking_for.held_elsewhere(&libraries)
            })
            .await
            .map_err(|error| trouble(&place, &error))?
        };
        if let Some(source) = elsewhere {
            return Ok(self.copy(&place, &source).await?);
        }
        let (url, audio) = match &claimed.route {
            Route::Search => match self.fetching.find(&claimed.song).await {
                MatchOutcome::Matched(candidate) => (candidate.url(), Audio::Opus),
                MatchOutcome::Held { candidates, reason } => {
                    return Ok(DownloadOutcome::Held { candidates, reason });
                }
                MatchOutcome::Failed(reason) => {
                    return Err(Trouble::Song(format!(
                        "{}. Check the internet connection, then try again.",
                        reason.trim_end_matches('.')
                    )));
                }
            },
            Route::Link { url } => (url.clone(), Audio::Opus),
            Route::LinkAudio { url } => (url.clone(), Audio::AsServed),
            Route::File { path } => return Ok(self.copy_file(claimed, &place, path).await?),
        };
        let got = self
            .fetching
            .fetch(&url, audio, &self.config.music_root)
            .await
            .map_err(|error| match error {
                YoutubeError::YtDlpNotFound => Trouble::Stage(failure::youtube(&error)),
                other => Trouble::Song(failure::sentence(&failure::youtube(&other))),
            })?;
        // Audio the library does not hold as it is becomes Opus (F3, F9); the temp folders live
        // until the file has landed.
        let converted;
        let (file, format) = if let Some(format) = got.format() {
            (got.file().to_path_buf(), format)
        } else {
            converted = ScratchFolder::new(&self.config.music_root)
                .map_err(|error| trouble(&place, &error))?;
            let out = converted.path().join("audio.opus");
            convert_file(got.file(), &out, Preset::OPUS)
                .await
                .map_err(|error| failure::sentence(&failure::library(&error)))?;
            (out, Format::Opus)
        };
        let cover = tags::tag(&file, &claimed.song, &claimed.id)
            .await
            .map_err(|error| failure::sentence(&failure::library(&error)))?;
        Ok(land(&place, format, &file, cover == Cover::Stored)?)
    }

    /// Lands a copy of `source`, a file of another library, at `place`. `source` is only read.
    async fn copy(&self, place: &Place, source: &Path) -> Result<DownloadOutcome, String> {
        let format = Format::of(source).unwrap_or_default();
        let scratch =
            ScratchFolder::new(&self.config.music_root).map_err(|error| trouble(place, &error))?;
        let copy = scratch.path().join(format!("copy.{}", format.extension()));
        let (from, to) = (source.to_path_buf(), copy.clone());
        blocking(move || std::fs::copy(from, to))
            .await
            .map_err(|error| trouble(place, &error))?;
        land(place, format, &copy, false)
    }
}

impl Intake {
    /// The route *this file* (F3): the file on a player is copied into the scratch area, gets the
    /// song's ID tag and nothing else, and lands like any other.
    async fn copy_file(
        &self,
        claimed: &Claimed,
        place: &Place,
        path: &Path,
    ) -> Result<DownloadOutcome, String> {
        let unreadable = |error: &dyn std::fmt::Display| {
            format!(
                "{} could not be read: {error}. Check that the player is still plugged in; the next import asks for it again.",
                path.display()
            )
        };
        let Some(format) = Format::of(path) else {
            return Err(unreadable(&"it is not an Opus, MP3 or M4A file"));
        };
        let scratch =
            ScratchFolder::new(&self.config.music_root).map_err(|error| trouble(place, &error))?;
        let copy = scratch.path().join(format!("copy.{}", format.extension()));
        let (from, to) = (path.to_path_buf(), copy.clone());
        blocking(move || std::fs::copy(from, to))
            .await
            .map_err(|error| unreadable(&error))?;
        let (tagged, id) = (copy.clone(), claimed.id.clone());
        tokio::task::spawn_blocking(move || tags::add_id(&tagged, &id))
            .await
            .map_err(|error| unreadable(&error))?
            .map_err(|error| unreadable(&error))?;
        land(place, format, &copy, false)
    }
}

/// Lands the finished `file` at `place`. A file that took the place meanwhile is the answer.
fn land(
    place: &Place,
    format: Format,
    file: &Path,
    has_cover: bool,
) -> Result<DownloadOutcome, String> {
    let part = tempfile::TempPath::try_from_path(file).map_err(|error| trouble(place, &error))?;
    let landed = landing::land(part, &place.path(format), Landing::Library)
        .map_err(|error| trouble(place, &error))?;
    let (format, has_cover) = match landed {
        Landed::Written => (format, has_cover),
        Landed::Existed => (
            place
                .present()
                .map_err(|error| trouble(place, &error))?
                .unwrap_or(format),
            false,
        ),
    };
    Ok(DownloadOutcome::Landed {
        path: place.path(format),
        format,
        has_cover,
    })
}

/// Runs file work on a blocking thread.
async fn blocking<T, F>(work: F) -> std::io::Result<T>
where
    T: Send + 'static,
    F: FnOnce() -> std::io::Result<T> + Send + 'static,
{
    tokio::task::spawn_blocking(work)
        .await
        .map_err(std::io::Error::other)?
}

/// Why a song was not taken.
enum Trouble {
    /// This song only: it is a failed song, with this reason.
    Song(String),
    /// Every song would meet it: the stage stops.
    Stage(ErrorInfo),
}

impl From<String> for Trouble {
    fn from(reason: String) -> Self {
        Self::Song(reason)
    }
}

/// A failed song's reason for a file system error at its place.
fn trouble(place: &Place, error: &std::io::Error) -> String {
    format!(
        "{} could not be read: {error}. Check that the music folder exists, then try again.",
        place.dir().display()
    )
}
