//! Sync out (F10, F11): one destination's sync run through the stage loop, from its first file to
//! its end. Each file written is noted in the store; the sync finishes itself and records what
//! the destination now holds.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, PoisonError};

use sdl_core::{Destination, DestinationChoice, Device, ErrorInfo, LibraryId, SongId};
use sdl_devices::{DestinationSync, SyncFile, WriteOutcome};
use sdl_store::{DiskSpace, Holds, Session, Store};
use tokio::sync::{Notify, watch};

use crate::stage::{Queue, run};
use crate::{failure, now_secs};

/// What one sync out is run with.
pub(crate) struct SyncOutArgs {
    /// The store.
    pub(crate) store: Store,
    /// Told after every change made to the store.
    pub(crate) changed: Arc<Notify>,
    /// The planned sync.
    pub(crate) sync: DestinationSync,
    /// Where it goes.
    pub(crate) destination: Destination,
    /// The library it sends from.
    pub(crate) library: LibraryId,
    /// What is sent and how.
    pub(crate) choice: DestinationChoice,
    /// The destination's free space and size.
    pub(crate) space: Option<DiskSpace>,
    /// The player it goes to, when it goes to one.
    pub(crate) player: Option<Device>,
    /// How many files are written at once.
    pub(crate) parallelism: usize,
}

/// How a sync out ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SyncEnd {
    /// Whether every file was written or already there.
    pub(crate) completed: bool,
}

/// How one file was settled.
enum Written {
    New,
    There,
    Failed(String),
}

/// What the sync has done so far.
struct Progress {
    waiting: VecDeque<SyncFile>,
    remaining: usize,
    written: Vec<SongId>,
    there: Vec<SongId>,
    failed: Vec<String>,
    /// The songs of the files that were tried and could not be written.
    not_written: Vec<SongId>,
}

/// The sync's files as a queue for the stage loop.
struct SyncQueue {
    progress: Mutex<Progress>,
    store: Store,
    destination: Destination,
    library: LibraryId,
    changed: Arc<Notify>,
    done: Notify,
}

impl Queue for SyncQueue {
    type Item = SyncFile;
    type Outcome = Written;

    fn claim(&self, how_many: usize) -> Result<Vec<SyncFile>, ErrorInfo> {
        let taken: Vec<SyncFile> = {
            let mut progress = self.progress.lock().unwrap_or_else(PoisonError::into_inner);
            let take = how_many.min(progress.waiting.len());
            progress.waiting.drain(..take).collect()
        };
        if !taken.is_empty() {
            let songs: Vec<SongId> = taken.iter().map(|file| file.song().clone()).collect();
            self.store
                .sync_out_take(&songs)
                .map_err(|error| failure::store(&error))?;
            self.changed.notify_one();
        }
        Ok(taken)
    }

    fn release(&self, item: &SyncFile) {
        self.progress
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .waiting
            .push_front(item.clone());
        // The file goes back to wait; the store's progress is session state, so a failure here
        // only leaves it showing the song in hand until the sync ends.
        if self.store.sync_out_put_back(item.song()).is_ok() {
            self.changed.notify_one();
        }
    }

    fn settle(&self, item: &SyncFile, outcome: Written) -> Result<(), ErrorInfo> {
        if matches!(outcome, Written::New) {
            self.store
                .note_written(&self.destination.id, now_secs())
                .map_err(|error| failure::store(&error))?;
        }
        // A file that is there is recorded at once, so the destination's numbers move while the
        // sync runs and a sync that is cut off has still recorded what it wrote.
        self.store
            .sync_out_settle(item.song())
            .map_err(|error| failure::store(&error))?;
        if matches!(outcome, Written::New | Written::There) {
            self.store
                .record_holds(
                    &self.destination.id,
                    &self.library,
                    std::slice::from_ref(item.song()),
                    &[],
                    now_secs(),
                    Holds::Scanned,
                )
                .map_err(|error| failure::store(&error))?;
            self.changed.notify_one();
        }
        self.changed.notify_one();
        let mut progress = self.progress.lock().unwrap_or_else(PoisonError::into_inner);
        match outcome {
            Written::New => progress.written.push(item.song().clone()),
            Written::There => progress.there.push(item.song().clone()),
            Written::Failed(reason) => {
                progress.failed.push(reason);
                progress.not_written.push(item.song().clone());
            }
        }
        progress.remaining = progress.remaining.saturating_sub(1);
        if progress.remaining == 0 {
            self.done.notify_one();
        }
        Ok(())
    }
}

/// Runs the sync out until every file is settled, `stop` says to stop (the file in hand is
/// finished) or a destination that is full ends it. Then the sync finishes itself, the store is
/// told what the destination holds, and a completed sync to a player offers it for eject.
pub(crate) async fn run_sync(args: SyncOutArgs, stop: watch::Receiver<bool>) -> SyncEnd {
    let sync = Arc::new(args.sync);
    let files = sync.files().to_vec();
    let nothing_to_write = files.is_empty();
    let queue = Arc::new(SyncQueue {
        progress: Mutex::new(Progress {
            remaining: files.len(),
            waiting: files.into(),
            written: Vec::new(),
            there: Vec::new(),
            failed: Vec::new(),
            not_written: Vec::new(),
        }),
        store: args.store.clone(),
        destination: args.destination.clone(),
        library: args.library.clone(),
        changed: Arc::clone(&args.changed),
        done: Notify::new(),
    });
    if nothing_to_write {
        // Only playlists: the sync is already done.
        queue.done.notify_one();
    }
    let mut notices: Vec<ErrorInfo> = Vec::new();
    notices.extend(begin(&args.store, &args.destination, files_total(&sync)).await);
    args.changed.notify_one();
    notices.extend(
        remember(
            &args.store,
            &args.destination,
            &args.choice,
            &args.library,
            args.space,
        )
        .await,
    );
    let ended = drive(
        &sync,
        &queue,
        &args.destination.name,
        args.parallelism,
        stop,
    )
    .await;
    notices.extend(ended.iter().cloned());
    let finished = sync.finish().await;
    notices.extend(finished.notices.into_iter().map(|message| ErrorInfo {
        message,
        advice: "The songs were copied all the same.".to_owned(),
    }));
    let (completed, there, not_found) = {
        let progress = queue
            .progress
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if !progress.failed.is_empty() {
            notices.push(ErrorInfo {
                message: format!("{} files could not be written", progress.failed.len()),
                advice: progress.failed.first().cloned().unwrap_or_default(),
            });
        }
        let there: Vec<SongId> = sync
            .already_there()
            .iter()
            .chain(&progress.there)
            .chain(&progress.written)
            .cloned()
            .collect();
        // Only a file that was tried and could not be written is recorded as not there; one the
        // sync never reached keeps the record it had.
        let not_found = progress.not_written.clone();
        (
            ended.is_none() && progress.remaining == 0 && progress.failed.is_empty(),
            there,
            not_found,
        )
    };
    let SyncOutArgs {
        store,
        changed,
        destination,
        library,
        player,
        ..
    } = args;
    let end = Ending {
        completed,
        there,
        not_found,
        library,
        player,
    };
    notices.extend(record_end(&store, &destination, end).await);
    for info in &notices {
        if let Err(error) = store.add_notice(info) {
            drop(error);
        }
    }
    changed.notify_one();
    SyncEnd { completed }
}

/// What a sync's end tells the store.
struct Ending {
    completed: bool,
    there: Vec<SongId>,
    not_found: Vec<SongId>,
    library: LibraryId,
    player: Option<Device>,
}

/// Records what the sync looked for, and offers a completed sync's player for eject.
async fn record_end(store: &Store, destination: &Destination, end: Ending) -> Option<ErrorInfo> {
    let (store, destination) = (store.clone(), destination.clone());
    let recorded = tokio::task::spawn_blocking(move || {
        let why = if end.completed {
            Holds::Synced
        } else {
            Holds::Scanned
        };
        store.end_sync_out()?;
        store.record_holds(
            &destination.id,
            &end.library,
            &end.there,
            &end.not_found,
            now_secs(),
            why,
        )?;
        if end.completed
            && let Some(player) = end.player
        {
            store.set_session(Session::Eject(Some(player)))?;
        }
        Ok(())
    })
    .await;
    match recorded {
        Ok(Err(error)) => Some(failure::store(&error)),
        _ => None,
    }
}

/// The files the sync writes.
fn files_total(sync: &DestinationSync) -> u64 {
    u64::try_from(sync.files().len()).unwrap_or(u64::MAX)
}

/// The sync's progress begins: where it goes and the files it writes. What went wrong is
/// answered.
async fn begin(store: &Store, destination: &Destination, total: u64) -> Option<ErrorInfo> {
    let (store, id) = (store.clone(), destination.id.clone());
    let begun = tokio::task::spawn_blocking(move || store.begin_sync_out(&id, total)).await;
    match begun {
        Ok(Err(error)) => Some(failure::store(&error)),
        _ => None,
    }
}

/// Start remembers the destination with its choices, library, free space and size, before the
/// first file is written. What went wrong is answered.
async fn remember(
    store: &Store,
    destination: &Destination,
    choice: &DestinationChoice,
    library: &LibraryId,
    space: Option<DiskSpace>,
) -> Option<ErrorInfo> {
    let (store, destination, choice, library) = (
        store.clone(),
        destination.clone(),
        choice.clone(),
        library.clone(),
    );
    let remembered = tokio::task::spawn_blocking(move || {
        store.remember_destination(&destination, &choice, Some(&library), space)
    })
    .await;
    match remembered {
        Ok(Err(error)) => Some(failure::store(&error)),
        _ => None,
    }
}

/// Runs the files through the stage loop until all are settled, `stop` is set, or the stage
/// ends with an error (a destination that is full), which is answered.
async fn drive(
    sync: &Arc<DestinationSync>,
    queue: &Arc<SyncQueue>,
    name: &str,
    parallelism: usize,
    mut stop: watch::Receiver<bool>,
) -> Option<ErrorInfo> {
    let job = {
        let (sync, name) = (Arc::clone(sync), name.to_owned());
        move |file: SyncFile| {
            let (sync, name) = (Arc::clone(&sync), name.clone());
            async move {
                match sync.write(&file).await {
                    WriteOutcome::Written => Ok(Written::New),
                    WriteOutcome::AlreadyThere => Ok(Written::There),
                    WriteOutcome::Failed(reason) => Ok(Written::Failed(reason)),
                    WriteOutcome::Full => Err(ErrorInfo {
                        message: format!("{name} is full"),
                        advice: "Free some space there or pick fewer songs. The files already copied stay."
                            .to_owned(),
                    }),
                }
            }
        }
    };
    let mut stage = run(Arc::clone(queue), job, parallelism);
    let ended = tokio::select! {
        () = queue.done.notified() => stage.drain().await,
        () = async {
            if stop.wait_for(|stopped| *stopped).await.is_err() {
                std::future::pending::<()>().await;
            }
        } => stage.drain().await,
        ended = stage.ended() => ended,
    };
    ended.err()
}
