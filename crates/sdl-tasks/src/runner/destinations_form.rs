//! The Destinations form's conversation (F10): what is on show is planned and recorded, the
//! planned sync is started, one per destination at a time, and a running sync can be stopped.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use sdl_core::{
    Command, Destination, DestinationAnswer, DestinationChoice, DestinationId, DestinationKind,
    DestinationsForm, Device, ErrorInfo, Library, LibraryId, Place, PlanStatus, SongId,
};
use sdl_devices::{DestinationSync, SendPlaylist, SendSong, Target, plan};
use sdl_library::converter::parallelism;
use sdl_store::{DiskSpace, Holds, SongSelection, Store};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};
use tokio::sync::watch;
use tokio::task::JoinSet;

use super::ctx::{Ctx, chosen};
use crate::sync_out::{SyncOutArgs, run_sync};
use crate::{failure, now_secs};

/// A sync that is planned and waits for Start.
struct Planned {
    sync: DestinationSync,
    destination: Destination,
    library: LibraryId,
    choice: DestinationChoice,
    space: Option<DiskSpace>,
    player: Option<Device>,
}

/// The plan that waits for Start, and which showing it is from: a plan worked out for a showing
/// that was replaced or closed meanwhile is dropped.
#[derive(Clone, Default)]
struct Plans {
    planned: Arc<Mutex<Option<Planned>>>,
    generation: Arc<AtomicU64>,
}

impl Plans {
    fn set(&self, planned: Option<Planned>) {
        *self.planned.lock().unwrap_or_else(PoisonError::into_inner) = planned;
    }

    fn take(&self) -> Option<Planned> {
        self.planned
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }
}

/// The Destinations form and the syncs out that run.
pub(crate) struct Destinations {
    plans: Plans,
    running: HashMap<DestinationId, watch::Sender<bool>>,
    sync_ended: UnboundedSender<DestinationId>,
    sync_ends: UnboundedReceiver<DestinationId>,
}

impl Destinations {
    pub(crate) fn new() -> Self {
        let (sync_ended, sync_ends) = tokio::sync::mpsc::unbounded_channel::<DestinationId>();
        Self {
            plans: Plans::default(),
            running: HashMap::new(),
            sync_ended,
            sync_ends,
        }
    }

    /// The Destinations form's commands: open, close, show a destination, start, stop.
    pub(crate) fn command(&mut self, ctx: &Ctx, tasks: &mut JoinSet<()>, command: Command) {
        let ctx = ctx.clone();
        match command {
            Command::OpenDestinations => {
                tasks.spawn(async move { open_destinations(&ctx).await });
            }
            Command::CloseDestinations => {
                self.plans.generation.fetch_add(1, Ordering::SeqCst);
                self.plans.set(None);
                ctx.set_destinations_form(None);
            }
            Command::ShowDestination(answer) => {
                let plans = self.plans.clone();
                tasks.spawn(async move { show(&ctx, &plans, answer).await });
            }
            Command::StartSyncOut => self.start_sync_out(&ctx, tasks),
            _ => self.stop_all(),
        }
    }

    /// Waits until a sync out has ended and answers its destination.
    pub(crate) async fn next_ended(&mut self) -> Option<DestinationId> {
        self.sync_ends.recv().await
    }

    /// A sync out ended.
    pub(crate) fn ended(&mut self, ctx: &Ctx, id: &DestinationId) {
        self.running.remove(id);
        if self.running.is_empty() {
            ctx.set_sync_out_running(false);
        }
    }

    /// Whether a sync out runs.
    pub(crate) fn busy(&self) -> bool {
        !self.running.is_empty()
    }

    /// Leaving: each sync out finishes the file in hand and is waited for.
    pub(crate) async fn stop(&mut self, ctx: &Ctx) {
        self.stop_all();
        // Each sync out says so when it has ended; they are waited for here until all have.
        while !self.running.is_empty() {
            let Some(id) = self.sync_ends.recv().await else {
                break;
            };
            self.running.remove(&id);
        }
        ctx.set_sync_out_running(false);
    }

    fn stop_all(&self) {
        for stop in self.running.values() {
            stop.send_replace(true);
        }
    }

    /// Starts the planned sync out, one per destination at a time.
    fn start_sync_out(&mut self, ctx: &Ctx, tasks: &mut JoinSet<()>) {
        let Some(planned) = self.plans.take() else {
            return;
        };
        if self.running.contains_key(&planned.destination.id) {
            // The plan waits for the sync that runs to end.
            self.plans.set(Some(planned));
            return;
        }
        let id = planned.destination.id.clone();
        let (stop, stopped) = watch::channel(false);
        self.running.insert(id.clone(), stop);
        ctx.set_sync_out_running(true);
        let args = SyncOutArgs {
            store: ctx.store.clone(),
            changed: Arc::clone(&ctx.changed),
            sync: planned.sync,
            destination: planned.destination,
            library: planned.library,
            choice: planned.choice,
            space: planned.space,
            player: planned.player,
            parallelism: parallelism().get(),
        };
        let ended = self.sync_ended.clone();
        tasks.spawn(async move {
            run_sync(args, stopped).await;
            drop(ended.send(id));
        });
    }
}

/// Opens the Destinations form: the chosen library's playlists, by file stem.
async fn open_destinations(ctx: &Ctx) {
    let playlists = match playlists_of_chosen(ctx).await {
        Ok(playlists) => playlists,
        Err(info) => {
            ctx.notice(&info);
            Vec::new()
        }
    };
    ctx.set_destinations_form(Some(DestinationsForm {
        playlists: playlists.into(),
        folders: Arc::from([]),
        plan: None,
    }));
}

/// The playlist files of the chosen library's sources, without `.m3u8`.
async fn playlists_of_chosen(ctx: &Ctx) -> Result<Vec<String>, ErrorInfo> {
    let library = chosen(ctx).await?;
    ctx.blocking(move |store| {
        Ok(store
            .sources(&library)?
            .into_iter()
            .filter_map(|info| info.file_name)
            .map(|file| {
                std::path::Path::new(&file)
                    .file_stem()
                    .map_or(file.clone(), |stem| stem.to_string_lossy().into_owned())
            })
            .collect())
    })
    .await
}

/// What is on show: planned on a blocking thread and put in the form. Nothing is saved until Start.
async fn show(ctx: &Ctx, plans: &Plans, answer: DestinationAnswer) {
    let generation = plans
        .generation
        .fetch_add(1, Ordering::SeqCst)
        .saturating_add(1);
    plans.set(None);
    ctx.update_destinations_form(|form| form.plan = Some(PlanStatus::Working));
    let library = match chosen(ctx).await {
        Ok(library) => library,
        Err(info) => return failed(ctx, &info),
    };
    let DestinationAnswer {
        destination,
        choice,
    } = answer;
    let player = match player_of(ctx, &destination).await {
        Ok(player) => player,
        Err(info) => return failed(ctx, &info),
    };
    let space = player.as_ref().map(|device| DiskSpace {
        free_bytes: Some(device.free_bytes),
        size_bytes: device.size_bytes,
    });
    let work = {
        let (store, config) = (ctx.store.clone(), ctx.config.clone());
        let (destination, choice, player, library) = (
            destination.clone(),
            choice.clone(),
            player.clone(),
            library.clone(),
        );
        tokio::task::spawn_blocking(move || {
            work_out(
                &store,
                &config,
                &library,
                &destination,
                &choice,
                player.as_ref(),
            )
        })
        .await
    };
    let sync = match work {
        Ok(Ok(sync)) => sync,
        Ok(Err(info)) => return failed(ctx, &info),
        Err(_) => return,
    };
    if plans.generation.load(Ordering::SeqCst) != generation {
        return;
    }
    let summary = sync.summary().clone();
    plans.set(Some(Planned {
        sync,
        destination,
        library,
        choice,
        space,
        player,
    }));
    ctx.update_destinations_form(|form| form.plan = Some(PlanStatus::Ready(summary)));
}

/// A plan that could not be made: a notice, and the form has no plan.
fn failed(ctx: &Ctx, info: &ErrorInfo) {
    ctx.notice(info);
    ctx.update_destinations_form(|form| form.plan = None);
}

/// The player a destination is, found in the watched list and mounted when it is not.
async fn player_of(ctx: &Ctx, destination: &Destination) -> Result<Option<Device>, ErrorInfo> {
    if destination.kind != DestinationKind::Player {
        return Ok(None);
    }
    let found = ctx
        .players
        .borrow()
        .iter()
        .find(|device| device.id() == destination.id.0)
        .cloned();
    let Some(device) = found else {
        return Err(ErrorInfo {
            message: format!("{} is not plugged in", destination.name),
            advice: "Plug it in, then choose it again.".to_owned(),
        });
    };
    if device.not_mounted.is_some() {
        return ctx.outside.mount(&device).await.map(Some);
    }
    Ok(Some(device))
}

/// Plans the sync; nothing is saved by it.
fn work_out(
    store: &Store,
    config: &sdl_core::Config,
    library: &LibraryId,
    destination: &Destination,
    choice: &DestinationChoice,
    player: Option<&Device>,
) -> Result<DestinationSync, ErrorInfo> {
    let store_error = |error: sdl_store::StoreError| failure::store(&error);
    let folder = Library::resolve(config, library);
    let selection = if choice.what.whole_library {
        SongSelection::Whole
    } else {
        SongSelection::Sources(
            sources_of(store, library, &choice.what.playlists)?
                .into_iter()
                .map(|(source, _, _)| source)
                .collect(),
        )
    };
    let songs: Vec<SendSong> = store
        .select(library, &selection)
        .map_err(store_error)?
        .into_iter()
        .map(|selected| SendSong {
            relative: Place::at(&folder, &selected.place).relative(selected.format),
            id: selected.id,
            file: selected.file,
        })
        .collect();
    let mut playlists = Vec::new();
    for (source, name, file) in sources_of(store, library, &choice.what.playlists)? {
        let listed = store.source_songs(library, &source).map_err(store_error)?;
        playlists.push(SendPlaylist {
            name,
            file,
            songs: listed
                .songs
                .iter()
                .map(|song| Place::at(&folder, &song.place))
                .collect(),
        });
    }
    let target = match player {
        Some(device) => Target::Player(device.clone()),
        None => Target::Folder(std::path::PathBuf::from(&destination.id.0)),
    };
    let sync = plan(target, songs, playlists, &config.music_root, choice)
        .map_err(|error| failure::devices(&error))?;
    // A destination the store already knows gets what the plan found recorded, so its line is
    // right before any sync. One never synced to is not known yet: nothing is saved for it (F10).
    let known = store
        .state(library, now_secs())
        .map_err(store_error)?
        .destinations
        .lines
        .iter()
        .any(|line| line.destination.id == destination.id);
    if known {
        let to_write: Vec<SongId> = sync
            .files()
            .iter()
            .map(|file| file.song().clone())
            .collect();
        store
            .record_holds(
                &destination.id,
                library,
                sync.already_there(),
                &to_write,
                now_secs(),
                Holds::Scanned,
            )
            .map_err(store_error)?;
    }
    Ok(sync)
}

/// The sources of `library` whose playlist file is one of `stems`: their ID, name and file name.
fn sources_of(
    store: &Store,
    library: &LibraryId,
    stems: &[String],
) -> Result<Vec<(sdl_core::SourceId, String, String)>, ErrorInfo> {
    let mut found = Vec::new();
    for stem in stems {
        let wanted = format!("{stem}.m3u8").to_lowercase();
        for info in store
            .sources(library)
            .map_err(|error| failure::store(&error))?
        {
            if let Some(file) = info.file_name.filter(|file| file.to_lowercase() == wanted) {
                found.push((info.source.id, info.source.name, file));
            }
        }
    }
    Ok(found)
}
