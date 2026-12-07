//! What the runner asks of the world outside: sources, players and tools. The runner is given
//! one of these when it is made, so tests give it stand-ins.

use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use futures::StreamExt as _;
use futures::future::BoxFuture;
use sdl_core::{Device, ErrorInfo, ListChoice, Pages, Tool};
use sdl_library::tags;
use sdl_store::FileTags;
use sdl_youtube::Linked;

use crate::{failure, tools};

/// Whether a stored Spotify sign-in could be used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Resumed {
    /// Signed in.
    SignedIn,
    /// The browser sign-in is needed.
    BrowserNeeded,
}

/// The outside world as the runner meets it.
pub trait Outside: Send + Sync + 'static {
    /// Tries the stored Spotify sign-in (F4).
    ///
    /// # Errors
    /// A notice when Spotify could not be asked.
    fn resume_sign_in(&self) -> BoxFuture<'_, Result<Resumed, ErrorInfo>>;

    /// Starts the browser sign-in: opens the browser and listens for the answer.
    ///
    /// # Errors
    /// A notice when the browser or the listener failed.
    fn begin_sign_in(&self) -> BoxFuture<'_, Result<(), ErrorInfo>>;

    /// Waits for the browser's answer and finishes the sign-in.
    ///
    /// # Errors
    /// A notice when the sign-in was refused or failed.
    fn finish_sign_in(&self) -> BoxFuture<'_, Result<(), ErrorInfo>>;

    /// Drops a sign-in that has begun, freeing its port.
    fn drop_sign_in(&self);

    /// A Keychain failure since this was last asked, in plain words (F4). It never blocks a sync;
    /// it is asked for from one place and becomes a notice.
    fn keychain_problem(&self) -> Option<String> {
        None
    }

    /// Liked Songs and each owned playlist, with counts (F4).
    ///
    /// # Errors
    /// A notice when Spotify could not be asked.
    fn lists(&self) -> BoxFuture<'_, Result<Vec<ListChoice>, ErrorInfo>>;

    /// The songs of one Spotify list, as pages (F4).
    fn spotify_pages(&self, list: ListChoice) -> Pages;

    /// What the link at `url` is and its pages, given the keys it has delivered before (F5).
    ///
    /// # Errors
    /// A notice naming the link when it cannot be read.
    fn link<'a>(
        &'a self,
        url: &'a str,
        delivered: Vec<String>,
    ) -> BoxFuture<'a, Result<Linked, ErrorInfo>>;

    /// The audio files under the ticked `folders` of `player`, as pages, given the keys the
    /// player delivered before (F4, F10).
    fn import_pages(&self, player: Device, folders: Vec<String>, delivered: Vec<String>) -> Pages;

    /// A player's top-level folders.
    ///
    /// # Errors
    /// A notice when the player cannot be read.
    fn folders<'a>(&'a self, player: &'a Device) -> BoxFuture<'a, Result<Vec<String>, ErrorInfo>>;

    /// Mounts a player that is not mounted and answers it as mounted.
    ///
    /// # Errors
    /// A notice with `diskutil`'s words.
    fn mount<'a>(&'a self, player: &'a Device) -> BoxFuture<'a, Result<Device, ErrorInfo>>;

    /// Unmounts a player.
    ///
    /// # Errors
    /// A notice with `diskutil`'s words.
    fn eject<'a>(&'a self, player: &'a Device) -> BoxFuture<'a, Result<(), ErrorInfo>>;

    /// The tags of one library file, as the reconcile at start reads them; `None` when they
    /// cannot be read (F14). Tests hold this call to hold the reconcile.
    fn read_file_tags(&self, path: &Path) -> Option<FileTags> {
        file_tags(path)
    }

    /// The tools not found on `PATH` (F13).
    fn missing_tools(&self) -> Vec<Tool>;

    /// Installs tools with mise.
    ///
    /// # Errors
    /// What mise said.
    fn install_tools<'a>(&'a self, tools: &'a [Tool]) -> BoxFuture<'a, Result<(), String>>;
}

/// The tags of one library file as the reconcile at start reads them (F14).
#[must_use]
pub fn file_tags(path: &Path) -> Option<FileTags> {
    tags::read(path).ok().map(|read| FileTags {
        song_id: read.song_id,
        title: read.title.unwrap_or_else(|| {
            path.file_stem()
                .map(|stem| stem.to_string_lossy().into_owned())
                .unwrap_or_default()
        }),
        artists: read.artists,
        album: read.album,
        has_genre: read.has_genre,
    })
}

/// What a Spotify sign-in is between its calls.
#[derive(Default)]
struct SignIn {
    session: Option<Arc<sdl_spotify::Session>>,
    pending: Option<sdl_spotify::PendingSignIn>,
    /// The Keychain could not be read when the stored sign-in was tried.
    keychain_problem: Option<String>,
}

/// The real world outside: Spotify, `yt-dlp`, players and mise.
pub struct Live {
    client_id: String,
    sign_in: Mutex<SignIn>,
}

impl Live {
    /// The real outside world, signing in to Spotify with the app's `client_id`.
    #[must_use]
    pub fn new(client_id: &str) -> Self {
        Self {
            client_id: client_id.to_owned(),
            sign_in: Mutex::new(SignIn::default()),
        }
    }

    fn sign_in(&self) -> std::sync::MutexGuard<'_, SignIn> {
        self.sign_in.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn session(&self) -> Result<Arc<sdl_spotify::Session>, ErrorInfo> {
        self.sign_in().session.clone().ok_or_else(|| ErrorInfo {
            message: "Spotify is not signed in".to_owned(),
            advice: "Open Sources and sign in, then sync again.".to_owned(),
        })
    }
}

impl Outside for Live {
    fn resume_sign_in(&self) -> BoxFuture<'_, Result<Resumed, ErrorInfo>> {
        Box::pin(async move {
            match sdl_spotify::resume(&self.client_id).await {
                Ok(sdl_spotify::Resumed::Session(session)) => {
                    self.sign_in().session = Some(Arc::from(session));
                    Ok(Resumed::SignedIn)
                }
                Ok(sdl_spotify::Resumed::BrowserNeeded { keychain_problem }) => {
                    self.sign_in().keychain_problem = keychain_problem;
                    Ok(Resumed::BrowserNeeded)
                }
                Err(error) => Err(ErrorInfo::from(error)),
            }
        })
    }

    fn keychain_problem(&self) -> Option<String> {
        let mut sign_in = self.sign_in();
        sign_in.keychain_problem.take().or_else(|| {
            sign_in
                .session
                .as_ref()
                .and_then(|session| session.keychain_problem())
        })
    }

    fn begin_sign_in(&self) -> BoxFuture<'_, Result<(), ErrorInfo>> {
        Box::pin(async move {
            let pending = sdl_spotify::begin(&self.client_id)
                .await
                .map_err(ErrorInfo::from)?;
            self.sign_in().pending = Some(pending);
            Ok(())
        })
    }

    fn finish_sign_in(&self) -> BoxFuture<'_, Result<(), ErrorInfo>> {
        Box::pin(async move {
            let pending = self.sign_in().pending.take().ok_or_else(|| ErrorInfo {
                message: "No sign-in is waiting".to_owned(),
                advice: "Open Sources and sign in again.".to_owned(),
            })?;
            let session = pending.finish().await.map_err(ErrorInfo::from)?;
            self.sign_in().session = Some(Arc::new(session));
            Ok(())
        })
    }

    fn drop_sign_in(&self) {
        self.sign_in().pending = None;
    }

    fn lists(&self) -> BoxFuture<'_, Result<Vec<ListChoice>, ErrorInfo>> {
        Box::pin(async move {
            let session = self.session()?;
            sdl_spotify::list_choices(&session)
                .await
                .map_err(ErrorInfo::from)
        })
    }

    fn spotify_pages(&self, list: ListChoice) -> Pages {
        match self.session() {
            Ok(session) => sdl_spotify::songs(&session, &list),
            Err(info) => futures::stream::once(async move { Err(info) }).boxed(),
        }
    }

    fn link<'a>(
        &'a self,
        url: &'a str,
        delivered: Vec<String>,
    ) -> BoxFuture<'a, Result<Linked, ErrorInfo>> {
        Box::pin(sdl_youtube::pages(url, delivered))
    }

    fn import_pages(&self, player: Device, folders: Vec<String>, delivered: Vec<String>) -> Pages {
        sdl_devices::import(player, folders, delivered)
    }

    fn folders<'a>(&'a self, player: &'a Device) -> BoxFuture<'a, Result<Vec<String>, ErrorInfo>> {
        Box::pin(async move {
            sdl_devices::folders(player)
                .await
                .map_err(|error| failure::devices(&error))
        })
    }

    fn mount<'a>(&'a self, player: &'a Device) -> BoxFuture<'a, Result<Device, ErrorInfo>> {
        Box::pin(async move {
            sdl_devices::mount(player)
                .await
                .map_err(|error| failure::devices(&error))
        })
    }

    fn eject<'a>(&'a self, player: &'a Device) -> BoxFuture<'a, Result<(), ErrorInfo>> {
        Box::pin(async move {
            sdl_devices::eject(player)
                .await
                .map_err(|error| failure::devices(&error))
        })
    }

    fn missing_tools(&self) -> Vec<Tool> {
        tools::missing()
    }

    fn install_tools<'a>(&'a self, tools: &'a [Tool]) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(tools::install(tools))
    }
}
