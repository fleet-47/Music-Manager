//! The queues the stages run over: songs in the store (F11).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use futures::future::BoxFuture;

use sdl_core::{
    Claimed, Config, DownloadOutcome, ErrorInfo, GenreOutcome, LibraryId, SongId, Stage,
};
use sdl_store::{SongSelection, Store};
use tokio::sync::Notify;

use crate::stage::Queue;
use crate::{failure, now_secs, sources_sync};

/// The download stage's queue: the store's wanted songs, oldest first (F11).
pub struct DownloadQueue {
    store: Store,
    changed: Arc<Notify>,
    config: Arc<Config>,
    /// One playlist rewrite at a time, so the file written last is from the newest read.
    playlists: Arc<Mutex<()>>,
}

impl DownloadQueue {
    /// The queue over `store`; `changed` is told after every change the stage makes to the store.
    #[must_use]
    pub fn new(store: Store, changed: Arc<Notify>, config: Arc<Config>) -> Self {
        Self {
            store,
            changed,
            config,
            playlists: Arc::default(),
        }
    }
}

impl DownloadQueue {
    /// Rewrites the playlist file of every source that names the song which just landed, so a
    /// song that landed as M4A is listed with that extension (F7). It runs on a blocking thread;
    /// a failure is a notice.
    fn rewrite_playlists(&self, landed: &Claimed) {
        let (store, config, landed, changed, playlists) = (
            self.store.clone(),
            Arc::clone(&self.config),
            landed.clone(),
            Arc::clone(&self.changed),
            Arc::clone(&self.playlists),
        );
        // Detached: the stage does not wait for the playlist files.
        drop(tokio::task::spawn_blocking(move || {
            // The store is read and the file written under one lock.
            let _one_at_a_time = playlists.lock().unwrap_or_else(PoisonError::into_inner);
            if let Err(info) = sources_sync::rewrite_playlists_naming(&store, &config, &landed)
                && let Err(error) = store.add_notice(&info)
            {
                drop(error);
            }
            changed.notify_one();
        }));
    }
}

impl Queue for DownloadQueue {
    type Item = Claimed;
    type Outcome = DownloadOutcome;

    fn claim(&self, how_many: usize) -> Result<Vec<Claimed>, ErrorInfo> {
        let claimed = self
            .store
            .claim(Stage::Download, how_many)
            .map_err(|error| failure::store(&error))?;
        if !claimed.is_empty() {
            self.changed.notify_one();
        }
        Ok(claimed)
    }

    fn release(&self, item: &Claimed) {
        // A release that fails leaves the song in hand until the app closes; there is nothing
        // the stage could do about it while it is ending.
        drop(self.store.release(&item.id));
        self.changed.notify_one();
    }

    fn settle(&self, item: &Claimed, outcome: DownloadOutcome) -> Result<(), ErrorInfo> {
        self.store
            .settle_download(&item.id, &outcome, now_secs())
            .map_err(|error| failure::store(&error))?;
        self.changed.notify_one();
        if matches!(outcome, DownloadOutcome::Landed { .. }) {
            self.rewrite_playlists(item);
        }
        Ok(())
    }
}

/// A song the genre stage has in hand and the file it is in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GenreItem {
    /// The claimed song.
    pub claimed: Claimed,
    /// Its file in the library.
    pub file: PathBuf,
}

/// The genre stage's queue: the store's downloaded songs waiting for a genre (F11).
pub struct GenreQueue {
    store: Store,
    changed: Arc<Notify>,
}

impl GenreQueue {
    /// The queue over `store`; `changed` is told after every change the stage makes to the store.
    #[must_use]
    pub const fn new(store: Store, changed: Arc<Notify>) -> Self {
        Self { store, changed }
    }
}

impl Queue for GenreQueue {
    type Item = GenreItem;
    type Outcome = GenreOutcome;

    fn claim(&self, how_many: usize) -> Result<Vec<GenreItem>, ErrorInfo> {
        let claimed = self
            .store
            .claim(Stage::Genre, how_many)
            .map_err(|error| failure::store(&error))?;
        let mut files: HashMap<SongId, PathBuf> = HashMap::new();
        let mut libraries: Vec<LibraryId> = Vec::new();
        for song in &claimed {
            if !libraries.contains(&song.library) {
                libraries.push(song.library.clone());
            }
        }
        for library in &libraries {
            let selected = self
                .store
                .select(library, &SongSelection::Whole)
                .map_err(|error| failure::store(&error))?;
            files.extend(selected.into_iter().map(|song| (song.id, song.file)));
        }
        let mut items = Vec::new();
        for song in claimed {
            match files.remove(&song.id) {
                Some(file) => items.push(GenreItem {
                    claimed: song,
                    file,
                }),
                // The song's file is not known any more: it is not this stage's to enrich.
                None => drop(self.store.release(&song.id)),
            }
        }
        if !items.is_empty() {
            self.changed.notify_one();
        }
        Ok(items)
    }

    fn release(&self, item: &GenreItem) {
        drop(self.store.release(&item.claimed.id));
        self.changed.notify_one();
    }

    fn settle(&self, item: &GenreItem, outcome: GenreOutcome) -> Result<(), ErrorInfo> {
        self.store
            .settle_genre(&item.claimed.id, outcome, now_secs())
            .map_err(|error| failure::store(&error))?;
        self.changed.notify_one();
        Ok(())
    }
}

/// What the genre job asks for one song: *enrich* (F6).
pub type Enrich = Arc<dyn Fn(Claimed, PathBuf) -> BoxFuture<'static, GenreOutcome> + Send + Sync>;

/// The genre stage's job: *enrich* one song; after *try later* it waits `wait` (F6).
pub fn genre_job(
    enrich: Enrich,
    wait: Duration,
) -> impl Fn(GenreItem) -> BoxFuture<'static, Result<GenreOutcome, ErrorInfo>> + Send + Sync + 'static
{
    move |item| {
        let enrich = Arc::clone(&enrich);
        Box::pin(async move {
            let outcome = enrich(item.claimed, item.file).await;
            if outcome == GenreOutcome::TryLater {
                tokio::time::sleep(wait).await;
            }
            Ok(outcome)
        })
    }
}
