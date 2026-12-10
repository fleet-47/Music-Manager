//! Start-up and the libraries (F11, F12): the libraries are saved and marked found, the found
//! ones are reconciled with their files in a task the command loop can stop, and a library made
//! later is marked found at once.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use sdl_core::{ErrorInfo, Library, LibraryId, NewLibraryError};
use sdl_store::{Session, StoreError};
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::task::JoinSet;

use super::ctx::Ctx;
use crate::now_secs;
use crate::scan::{ReadTags, scan as scan_library};

/// The start-up reconcile as the command loop keeps it: it says when it has ended, and it stops
/// when told to or when this is dropped.
pub(crate) struct Scan {
    stop: Arc<AtomicBool>,
    ended: UnboundedReceiver<()>,
}

impl Scan {
    /// Waits until the reconcile has ended; after that it never answers again.
    pub(crate) async fn ended(&mut self) -> Option<()> {
        self.ended.recv().await
    }

    /// Tells a reconcile that still reads files to stop.
    pub(crate) fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

impl Drop for Scan {
    /// Whatever ends the pipeline, a reconcile that still reads files is told to stop.
    fn drop(&mut self) {
        self.stop();
    }
}

/// The libraries whose folders were found at start, to be reconciled.
pub(crate) struct Found(Vec<(LibraryId, Library)>);

/// Start (F11): the owner's library and every library folder found are saved, the ones whose
/// folder is there are marked found, and the rest are named in a notice.
pub(crate) async fn libraries(ctx: &Ctx) -> Found {
    Found(start_up(ctx).await)
}

/// Reconciles the libraries `found` with their files in a task of `tasks`, reading tags with
/// `read`.
pub(crate) fn scan(ctx: &Ctx, tasks: &mut JoinSet<()>, found: Found, read: ReadTags) -> Scan {
    let Found(found) = found;
    let stop = Arc::new(AtomicBool::new(false));
    let (reconcile_ended, ended) = tokio::sync::mpsc::unbounded_channel::<()>();
    let (ctx, task_stop) = (ctx.clone(), Arc::clone(&stop));
    tasks.spawn(async move {
        reconcile_libraries(&ctx, found, &task_stop, &read).await;
        reconcile_ended.send(()).ok();
    });
    Scan { stop, ended }
}

/// Makes a library (F12): its folder, with a FAT-safe name, and its row in the store.
pub(crate) async fn make_library(ctx: &Ctx, name: String) {
    let config = Arc::clone(&ctx.config);
    let made = tokio::task::spawn_blocking(move || Library::create(&config, &name)).await;
    let library = match made {
        Ok(Ok(library)) => library,
        Ok(Err(error)) => {
            let advice = match &error {
                NewLibraryError::Io(_) => {
                    "Check that the music folder exists and has free space, then try again."
                }
                NewLibraryError::Empty | NewLibraryError::Exists(_) => {
                    "Type another name and try again."
                }
            };
            return ctx.notice(&ErrorInfo {
                message: error.to_string(),
                advice: advice.to_owned(),
            });
        }
        Err(_) => return,
    };
    let (id, name) = (library.id(), library.name().to_owned());
    // Only the command loop marks libraries found, so this read and write are not raced.
    let saved = ctx
        .blocking(move |store| {
            store.save_library(&id, &name)?;
            let mut found: Vec<LibraryId> = store
                .state(&id, now_secs())?
                .libraries
                .iter()
                .filter(|summary| summary.reachable)
                .map(|summary| summary.id.clone())
                .collect();
            if !found.contains(&id) {
                found.push(id);
            }
            store.set_session(Session::LibrariesFound(found))
        })
        .await;
    if let Err(info) = saved {
        ctx.notice(&info);
    }
    ctx.touch();
}

/// Start (F11): the owner's library and every library folder found are saved, the ones whose
/// folder is there are marked found, and the rest are named in a notice. The libraries found are
/// returned, to be reconciled with their files.
async fn start_up(ctx: &Ctx) -> Vec<(LibraryId, Library)> {
    let config = Arc::clone(&ctx.config);
    let prepared = ctx
        .blocking({
            let config = Arc::clone(&config);
            move |store| {
                let own = Library::mine(&config);
                store.save_library(&LibraryId::Own, own.name())?;
                if config.music_root.is_dir() {
                    std::fs::create_dir_all(own.root()).map_err(|error| StoreError::File {
                        path: own.root().to_string_lossy().into_owned(),
                        message: error.to_string(),
                    })?;
                }
                for library in Library::list(&config).unwrap_or_default() {
                    store.save_library(&library.id(), library.name())?;
                }
                let chosen = store.chosen_library()?;
                let state = store.state(&chosen, now_secs())?;
                Ok(state
                    .libraries
                    .iter()
                    .map(|summary| summary.id.clone())
                    .collect::<Vec<_>>())
            }
        })
        .await;
    let ids = match prepared {
        Ok(ids) => ids,
        Err(info) => {
            ctx.notice(&info);
            return Vec::new();
        }
    };
    let mut found = Vec::new();
    let mut missing = Vec::new();
    for id in ids {
        let library = Library::resolve(&config, &id);
        if library.root().try_exists().unwrap_or(false) {
            found.push((id, library));
        } else {
            missing.push(library);
        }
    }
    let marked: Vec<LibraryId> = found.iter().map(|(id, _)| id.clone()).collect();
    if let Err(info) = ctx
        .blocking(move |store| store.set_session(Session::LibrariesFound(marked)))
        .await
    {
        ctx.notice(&info);
    }
    for library in &missing {
        ctx.notice(&ErrorInfo {
            message: format!("{} was not found", library.root().display()),
            advice: "Check that the folder is there, then start sdl again. Nothing was changed in that library."
                .to_owned(),
        });
    }
    ctx.touch();
    found
}

/// Reconciles each library found with its files (F14), one at a time, until `stop` is set.
async fn reconcile_libraries(
    ctx: &Ctx,
    found: Vec<(LibraryId, Library)>,
    stop: &Arc<AtomicBool>,
    read: &ReadTags,
) {
    if found.is_empty() {
        return;
    }
    set_reading(ctx, true).await;
    for (id, library) in found {
        if stop.load(Ordering::SeqCst) {
            break;
        }
        let stop = Arc::clone(stop);
        let read = Arc::clone(read);
        let outcome = ctx
            .blocking(move |store| scan_library(&store, &library, &id, &stop, &read))
            .await;
        if let Err(info) = outcome {
            ctx.notice(&info);
        }
        ctx.touch();
    }
    set_reading(ctx, false).await;
}

/// Records whether the libraries' files are being read (F14) and publishes.
async fn set_reading(ctx: &Ctx, reading: bool) {
    if let Err(info) = ctx
        .blocking(move |store| store.set_session(Session::ReadingLibrary(reading)))
        .await
    {
        ctx.notice(&info);
    }
    ctx.touch();
}
