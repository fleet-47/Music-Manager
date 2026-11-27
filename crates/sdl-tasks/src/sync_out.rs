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
pub struct SyncOutArgs {
    /// The store.
    pub store: Store,
    /// Told after every change made to the store.
    pub changed: Arc<Notify>,
    /// The planned sync.
    pub sync: DestinationSync,
    /// Where it goes.
    pub destination: Destination,
    /// The library it sends from.
    pub library: LibraryId,
    /// What is sent and how.
    pub choice: DestinationChoice,
    /// The destination's free space and size.
    pub space: Option<DiskSpace>,
    /// The player it goes to, when it goes to one.
    pub player: Option<Device>,
    /// How many files are written at once.
    pub parallelism: usize,
}

/// How a sync out ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SyncEnd {
    /// Whether every file was written or already there.
    pub completed: bool,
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
}

/// The sync's files as a queue for the stage loop.
struct SyncQueue {
    progress: Mutex<Progress>,
    store: Store,
    destination: Destination,
    changed: Arc<Notify>,
    done: Notify,
}

impl Queue for SyncQueue {
    type Item = SyncFile;
    type Outcome = Written;

    fn claim(&self, how_many: usize) -> Result<Vec<SyncFile>, ErrorInfo> {
        let mut progress = self.progress.lock().unwrap_or_else(PoisonError::into_inner);
        let take = how_many.min(progress.waiting.len());
        Ok(progress.waiting.drain(..take).collect())
    }

    fn release(&self, item: &SyncFile) {
        self.progress
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .waiting
            .push_front(item.clone());
    }

    fn settle(&self, item: &SyncFile, outcome: Written) -> Result<(), ErrorInfo> {
        if matches!(outcome, Written::New) {
            self.store
                .note_written(&self.destination.id, now_secs())
                .map_err(|error| failure::store(&error))?;
            self.changed.notify_one();
        }
        let mut progress = self.progress.lock().unwrap_or_else(PoisonError::into_inner);
        match outcome {
            Written::New => progress.written.push(item.song().clone()),
            Written::There => progress.there.push(item.song().clone()),
            Written::Failed(reason) => progress.failed.push(reason),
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
pub async fn run_sync(args: SyncOutArgs, stop: watch::Receiver<bool>) -> SyncEnd {
    let sync = Arc::new(args.sync);
    let files = sync.files().to_vec();
    let queue = Arc::new(SyncQueue {
        progress: Mutex::new(Progress {
            remaining: files.len(),
            waiting: files.into(),
            written: Vec::new(),
            there: Vec::new(),
            failed: Vec::new(),
        }),
        store: args.store.clone(),
        destination: args.destination.clone(),
        changed: Arc::clone(&args.changed),
        done: Notify::new(),
    });
    let ended = drive(
        &sync,
        &queue,
        &args.destination.name,
        args.parallelism,
        stop,
    )
    .await;
    let mut notices: Vec<ErrorInfo> = ended.iter().cloned().collect();
    let finished = sync.finish().await;
    notices.extend(finished.notices.into_iter().map(|message| ErrorInfo {
        message,
        advice: "The songs were copied all the same.".to_owned(),
    }));
    let (completed, there) = {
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
        (
            ended.is_none() && progress.remaining == 0 && progress.failed.is_empty(),
            there,
        )
    };
    let SyncOutArgs {
        store,
        changed,
        destination,
        library,
        choice,
        space,
        player,
        ..
    } = args;
    let recorded = tokio::task::spawn_blocking({
        let (store, destination) = (store.clone(), destination.clone());
        move || {
            store.remember_destination(&destination, &choice, Some(&library), space)?;
            let why = if completed {
                Holds::Synced
            } else {
                Holds::Scanned
            };
            store.record_holds(&destination.id, &library, &there, now_secs(), why)?;
            if completed && let Some(player) = player {
                store.set_session(Session::Eject(Some(player)))?;
            }
            Ok(())
        }
    })
    .await;
    if let Ok(Err(error)) = recorded {
        notices.push(failure::store(&error));
    }
    for info in &notices {
        if let Err(error) = store.add_notice(info) {
            drop(error);
        }
    }
    changed.notify_one();
    SyncEnd { completed }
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
