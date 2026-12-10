//! What every task of the pipeline shares, and the publisher: the state is read from the store
//! after every change and sent to the screen (F11).

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use sdl_core::{
    Config, DestinationsForm, Device, ErrorInfo, Library, LibraryId, NoticeKind, SourcesForm,
    State, ToolsStatus,
};
use sdl_store::{Session, SongsOpen, Store, StoreError};
use tokio::sync::{Notify, watch};

use crate::outside::Outside;
use crate::{failure, now_secs};

/// What every task of the pipeline shares.
#[derive(Clone)]
pub(crate) struct Ctx {
    pub(crate) store: Store,
    pub(crate) config: Arc<Config>,
    pub(crate) outside: Arc<dyn Outside>,
    pub(crate) changed: Arc<Notify>,
    pub(crate) download_wake: Arc<Mutex<Option<Arc<Notify>>>>,
    pub(crate) players: watch::Receiver<Arc<[Device]>>,
    pub(crate) state: Arc<watch::Sender<State>>,
}

impl Ctx {
    /// The context of a new pipeline that publishes on `state`.
    pub(crate) fn new(
        store: Store,
        config: Config,
        outside: Arc<dyn Outside>,
        players: watch::Receiver<Arc<[Device]>>,
        state: watch::Sender<State>,
    ) -> Self {
        Self {
            store,
            config: Arc::new(config),
            outside,
            changed: Arc::new(Notify::new()),
            download_wake: Arc::default(),
            players,
            state: Arc::new(state),
        }
    }

    /// Puts the Sources form in the store's session state, or clears it.
    pub(crate) fn set_sources_form(&self, form: Option<SourcesForm>) {
        self.session(Session::SourcesForm(form));
    }

    /// Changes the Sources form while it is open; a form that has been closed stays closed. The
    /// store reads, changes and writes it in one step, so two conversations never undo each
    /// other's change.
    pub(crate) fn update_sources_form(&self, change: impl FnOnce(&mut SourcesForm)) {
        if let Err(error) = self.store.update_sources_form(change) {
            self.notice(&failure::store(&error));
        }
        self.touch();
    }

    /// Puts the Destinations form in the store's session state, or clears it.
    pub(crate) fn set_destinations_form(&self, form: Option<DestinationsForm>) {
        self.session(Session::DestinationsForm(form));
    }

    /// Changes the Destinations form while it is open, in one step of the store.
    pub(crate) fn update_destinations_form(&self, change: impl FnOnce(&mut DestinationsForm)) {
        if let Err(error) = self.store.update_destinations_form(change) {
            self.notice(&failure::store(&error));
        }
        self.touch();
    }

    /// Sets one piece of this run's state and publishes.
    pub(crate) fn session(&self, piece: Session) {
        if let Err(error) = self.store.set_session(piece) {
            self.notice(&failure::store(&error));
        }
        self.touch();
    }

    /// Opens Review or the attention list, or closes it.
    pub(crate) fn set_songs_open(&self, open: Option<SongsOpen>) {
        if let Err(error) = self.store.set_session(Session::SongsOpen(open)) {
            self.notice(&failure::store(&error));
        }
        self.touch();
    }

    /// Records whether a sync out runs and publishes.
    pub(crate) fn set_sync_out_running(&self, running: bool) {
        if let Err(error) = self.store.set_session(Session::SyncOutRunning(running)) {
            self.notice(&failure::store(&error));
        }
        self.touch();
    }

    /// Something changed in the store: the state is read and published again.
    pub(crate) fn touch(&self) {
        self.changed.notify_one();
    }

    /// Adds a notice and publishes.
    pub(crate) fn notice(&self, info: &ErrorInfo) {
        self.notice_of(NoticeKind::Problem, info);
    }

    /// Adds a notice of a kind and publishes.
    pub(crate) fn notice_of(&self, kind: NoticeKind, info: &ErrorInfo) {
        if let Err(error) = self.store.add_notice_of(kind, info) {
            // The store itself is failing; there is nowhere left to say so.
            drop(error);
        }
        self.touch();
    }

    /// Records whether downloads are paused and publishes.
    pub(crate) fn set_paused(&self, paused: bool) {
        if let Err(error) = self.store.set_session(Session::DownloadsPaused(paused)) {
            self.notice(&failure::store(&error));
        }
        self.touch();
    }

    /// Tells the download stage, when it runs, that there are more songs wanted.
    pub(crate) fn wake_downloads(&self) {
        if let Some(wake) = &*self
            .download_wake
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
        {
            wake.notify_one();
        }
    }

    /// Runs store work on a blocking thread.
    pub(crate) async fn blocking<T, F>(&self, work: F) -> Result<T, ErrorInfo>
    where
        T: Send + 'static,
        F: FnOnce(Store) -> Result<T, StoreError> + Send + 'static,
    {
        let store = self.store.clone();
        tokio::task::spawn_blocking(move || work(store))
            .await
            .map_err(|error| ErrorInfo {
                message: error.to_string(),
                advice: String::new(),
            })?
            .map_err(|error| failure::store(&error))
    }
}

/// The library the screen is on.
pub(crate) async fn chosen(ctx: &Ctx) -> Result<LibraryId, ErrorInfo> {
    ctx.blocking(|store| store.chosen_library()).await
}

/// The chosen library when its folder was found at start (F12); otherwise a notice names the
/// folder, nothing is done for the library, and it is `None`.
pub(crate) async fn ready(ctx: &Ctx) -> Option<LibraryId> {
    match chosen(ctx).await {
        Ok(library) => {
            let looked = library.clone();
            let found = ctx
                .blocking(move |store| {
                    Ok(store
                        .state(&looked, now_secs())?
                        .libraries
                        .iter()
                        .any(|summary| summary.id == looked && summary.reachable))
                })
                .await;
            match found {
                Ok(true) => Some(library),
                Ok(false) => {
                    ctx.notice(&ErrorInfo {
                        message: format!(
                            "{} was not found",
                            Library::resolve(&ctx.config, &library).root().display()
                        ),
                        advice: "Downloads for this library wait until the folder is back. Nothing was changed in it."
                            .to_owned(),
                    });
                    None
                }
                Err(info) => {
                    ctx.notice(&info);
                    None
                }
            }
        }
        Err(info) => {
            ctx.notice(&info);
            None
        }
    }
}

/// The tools check as the store holds it; a store that cannot be read is a notice.
pub(crate) async fn tools(ctx: &Ctx) -> Option<ToolsStatus> {
    let read = ctx
        .blocking(|store| Ok(store.state(&store.chosen_library()?, now_secs())?.tools))
        .await;
    match read {
        Ok(status) => Some(status),
        Err(info) => {
            ctx.notice(&info);
            None
        }
    }
}

/// Reads the whole state from the store on a blocking thread.
pub(crate) async fn read_state(ctx: &Ctx) -> Option<State> {
    let store = ctx.store.clone();
    let read = tokio::task::spawn_blocking(move || {
        let library = store.chosen_library()?;
        store.state(&library, now_secs())
    })
    .await;
    match read {
        Ok(Ok(next)) => Some(next),
        Ok(Err(error)) => {
            drop(ctx.store.add_notice(&failure::store(&error)));
            None
        }
        Err(_) => None,
    }
}

/// Publishes the state after every change to the store, one read at a time: a change that
/// arrives while a read is under way causes one more read. While a stage finished a song in the
/// last 30 minutes it also publishes every `republish`, so the rate falls when work stops.
pub(crate) async fn publish(ctx: Ctx, republish: Duration) {
    let mut lately = false;
    loop {
        tokio::select! {
            () = ctx.changed.notified() => {}
            () = tokio::time::sleep(republish), if lately => {}
        }
        let Some(next) = read_state(&ctx).await else {
            continue;
        };
        lately = [
            &next.sources.finished,
            &next.library.finished,
            &next.destinations.finished,
        ]
        .iter()
        .any(|finished| finished.per_minute.iter().any(|count| *count > 0));
        ctx.state.send_replace(next);
    }
}
