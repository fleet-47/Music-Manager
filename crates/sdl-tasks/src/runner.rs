//! The runner (F11): the only thing the screen talks to. It receives commands, keeps the stages
//! alive and publishes the state, which is read from the store after every change.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, UNIX_EPOCH};

use futures::future::BoxFuture;
use sdl_core::{
    Claimed, Command, Config, DestinationId, DestinationsForm, Device, DownloadOutcome, ErrorInfo,
    InstallOutcome, Library, LibraryId, ListChoice, NewLibraryError, PipelineHandle, ReviewChoice,
    SongId, Source, SourceId, SourceKind, SourcesForm, State, ToolsStatus, library_files,
};
use sdl_library::converter::parallelism;
use sdl_store::{SeenFile, Session, SongsOpen, Store, StoreError};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};
use tokio::sync::{Notify, watch};
use tokio::task::{AbortHandle, JoinHandle, JoinSet};

use crate::destinations::{self, Planned};
use crate::intake::Intake;
use crate::outside::Outside;
use crate::queues::{DownloadQueue, Enrich, GenreQueue, genre_job};
use crate::stage::{Stage, run as run_stage};
use crate::sync_out::{SyncOutArgs, run_sync};
use crate::{failure, forms, now_secs, sources_sync};

/// The job the download stage runs on each claimed song: intake (F3).
pub type DownloadJob =
    Arc<dyn Fn(Claimed) -> BoxFuture<'static, Result<DownloadOutcome, ErrorInfo>> + Send + Sync>;

/// The jobs the stages run.
pub struct Jobs {
    /// The download stage's job.
    pub download: DownloadJob,
    /// The genre stage's job.
    pub enrich: Enrich,
}

impl Jobs {
    /// The real jobs: intake over `YouTube`, and `MusicBrainz` for genres.
    #[must_use]
    pub fn live(config: &Config) -> Self {
        let intake = Arc::new(Intake::live(config.clone()));
        Self {
            download: Arc::new(move |claimed| {
                let intake = Arc::clone(&intake);
                Box::pin(async move { intake.take(&claimed).await })
            }),
            enrich: Arc::new(|claimed, file| {
                Box::pin(async move {
                    sdl_library::genres::enrich(&file, &claimed.id, &claimed.song).await
                })
            }),
        }
    }
}

/// Waits the runner keeps (F6, F11).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tuning {
    /// How often the state is published while a stage finished a song lately.
    pub republish: Duration,
    /// How long the genre stage waits after *try later*.
    pub genre_wait: Duration,
}

impl Default for Tuning {
    fn default() -> Self {
        Self {
            republish: Duration::from_secs(60),
            genre_wait: Duration::from_secs(60),
        }
    }
}

/// What the runner is made from.
pub struct Parts {
    /// The settings.
    pub config: Config,
    /// The folder the old settings files are imported from once; `None` imports nothing.
    pub config_dir: Option<PathBuf>,
    /// The store.
    pub store: Store,
    /// The world outside.
    pub outside: Arc<dyn Outside>,
    /// The jobs the stages run.
    pub jobs: Jobs,
    /// The players plugged in, kept current.
    pub players: watch::Receiver<Arc<[Device]>>,
    /// The waits.
    pub tuning: Tuning,
}

impl Parts {
    /// The parts with their usual choices: the real jobs, no old files, no players.
    #[must_use]
    pub fn new(config: Config, store: Store, outside: Arc<dyn Outside>) -> Self {
        let jobs = Jobs::live(&config);
        let (_, players) = watch::channel(Arc::from(Vec::new()));
        Self {
            config,
            config_dir: None,
            store,
            outside,
            jobs,
            players,
            tuning: Tuning::default(),
        }
    }
}

/// What every task of the pipeline shares.
#[derive(Clone)]
pub(crate) struct Ctx {
    pub(crate) store: Store,
    pub(crate) config: Arc<Config>,
    pub(crate) outside: Arc<dyn Outside>,
    changed: Arc<Notify>,
    download_wake: Arc<Mutex<Option<Arc<Notify>>>>,
    found: Arc<Mutex<HashSet<LibraryId>>>,
    sources_form: Arc<Mutex<Option<SourcesForm>>>,
    lists: Arc<Mutex<Vec<ListChoice>>>,
    destinations_form: Arc<Mutex<Option<DestinationsForm>>>,
    pub(crate) players: watch::Receiver<Arc<[Device]>>,
    pub(crate) generation: Arc<AtomicU64>,
    state: Arc<watch::Sender<State>>,
    tools: Arc<Mutex<ToolsStatus>>,
    planned: Arc<Mutex<Option<Planned>>>,
}

impl Ctx {
    /// Puts the Sources form in the store's session state, or clears it.
    pub(crate) fn set_sources_form(&self, form: Option<SourcesForm>) {
        let mut mirror = self
            .sources_form
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        (*mirror).clone_from(&form);
        if let Err(error) = self.store.set_session(Session::SourcesForm(form)) {
            self.notice(&failure::store(&error));
        }
        self.touch();
    }

    /// Changes the Sources form while it is open; a form that has been closed stays closed.
    pub(crate) fn update_sources_form(&self, change: impl FnOnce(&mut SourcesForm)) {
        let mut mirror = self
            .sources_form
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let Some(form) = mirror.as_mut() else {
            return;
        };
        change(form);
        let written = form.clone();
        if let Err(error) = self.store.set_session(Session::SourcesForm(Some(written))) {
            self.notice(&failure::store(&error));
        }
        self.touch();
    }

    /// Puts the Destinations form in the store's session state, or clears it.
    pub(crate) fn set_destinations_form(&self, form: Option<DestinationsForm>) {
        let mut mirror = self
            .destinations_form
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        (*mirror).clone_from(&form);
        if let Err(error) = self.store.set_session(Session::DestinationsForm(form)) {
            self.notice(&failure::store(&error));
        }
        self.touch();
    }

    /// Changes the Destinations form while it is open.
    pub(crate) fn update_destinations_form(&self, change: impl FnOnce(&mut DestinationsForm)) {
        let mut mirror = self
            .destinations_form
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let Some(form) = mirror.as_mut() else {
            return;
        };
        change(form);
        let written = form.clone();
        if let Err(error) = self
            .store
            .set_session(Session::DestinationsForm(Some(written)))
        {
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

    /// The tools check as it stands now, and the new one when `change` says so.
    pub(crate) fn tools(&self) -> ToolsStatus {
        self.tools
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Records the tools check.
    pub(crate) fn set_tools(&self, status: ToolsStatus) {
        *self.tools.lock().unwrap_or_else(PoisonError::into_inner) = status.clone();
        self.session(Session::Tools(status));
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

    /// Keeps the plan that waits for Start, or forgets it.
    pub(crate) fn set_planned(&self, planned: Option<Planned>) {
        *self.planned.lock().unwrap_or_else(PoisonError::into_inner) = planned;
    }

    /// Takes the plan that waits for Start.
    pub(crate) fn take_planned(&self) -> Option<Planned> {
        self.planned
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }

    /// The Spotify playlist the form offered under this ID, as a source.
    pub(crate) fn offered_playlist(&self, id: &SourceId) -> Option<Source> {
        self.lists
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .find(|list| list.id == id.0)
            .map(|list| Source {
                id: id.clone(),
                kind: SourceKind::SpotifyPlaylist,
                name: list.name.clone(),
                address: None,
            })
    }

    /// Keeps the Spotify lists the form offered, to name the ones that are ticked.
    pub(crate) fn remember_lists(&self, lists: Vec<ListChoice>) {
        *self.lists.lock().unwrap_or_else(PoisonError::into_inner) = lists;
    }

    /// Something changed in the store: the state is read and published again.
    pub(crate) fn touch(&self) {
        self.changed.notify_one();
    }

    /// Adds a notice and publishes.
    pub(crate) fn notice(&self, info: &ErrorInfo) {
        if let Err(error) = self.store.add_notice(info) {
            // The store itself is failing; there is nowhere left to say so.
            drop(error);
        }
        self.touch();
    }

    /// Whether `library`'s folder was found at start (F12). When it was not, nothing is done for
    /// the library and a notice names the folder.
    pub(crate) fn library_found(&self, library: &LibraryId) -> bool {
        let found = self
            .found
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains(library);
        if !found {
            self.notice(&ErrorInfo {
                message: format!(
                    "{} was not found",
                    Library::resolve(&self.config, library).root().display()
                ),
                advice: "Downloads for this library wait until the folder is back. Nothing was changed in it."
                    .to_owned(),
            });
        }
        found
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

/// The running pipeline. Dropping it ends everything it started.
#[derive(Debug)]
pub struct Runner {
    task: JoinHandle<()>,
}

impl Runner {
    /// Starts the pipeline: it takes commands from `handle` and publishes the state on it.
    ///
    /// # Errors
    /// An old settings file that cannot be read stops the start, naming the file; nothing is
    /// renamed (F14).
    pub async fn start(parts: Parts, handle: PipelineHandle) -> Result<Self, StoreError> {
        if let Some(folder) = parts.config_dir.clone() {
            let store = parts.store.clone();
            tokio::task::spawn_blocking(move || store.import_old_files(&folder))
                .await
                .map_err(|error| StoreError::File {
                    path: String::new(),
                    message: error.to_string(),
                })??;
        }
        let ctx = Ctx {
            store: parts.store.clone(),
            config: Arc::new(parts.config.clone()),
            outside: Arc::clone(&parts.outside),
            changed: Arc::new(Notify::new()),
            download_wake: Arc::default(),
            found: Arc::default(),
            sources_form: Arc::default(),
            lists: Arc::default(),
            destinations_form: Arc::default(),
            players: parts.players.clone(),
            generation: Arc::default(),
            state: Arc::new(handle.state),
            tools: Arc::default(),
            planned: Arc::default(),
        };
        Ok(Self {
            task: tokio::spawn(run(ctx, parts, handle.commands)),
        })
    }

    /// Waits until the pipeline has ended (after a quit).
    pub async fn finished(mut self) {
        drop((&mut self.task).await);
    }
}

impl Drop for Runner {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// The stages the runner keeps.
struct Stages {
    genre: Option<Stage>,
    download: Option<Stage>,
}

impl Stages {
    /// Waits for a stage to end by itself, which it does only with an error. A genre stage that
    /// ended is gone; a download stage that ended leaves downloads paused.
    async fn ended(&mut self, ctx: &Ctx) -> Result<(), ErrorInfo> {
        enum Which {
            Genre,
            Download,
        }
        let (which, ended) = tokio::select! {
            ended = async {
                match self.genre.as_mut() {
                    Some(stage) => stage.ended().await,
                    None => std::future::pending().await,
                }
            } => (Which::Genre, ended),
            ended = async {
                match self.download.as_mut() {
                    Some(stage) => stage.ended().await,
                    None => std::future::pending().await,
                }
            } => (Which::Download, ended),
        };
        match which {
            Which::Genre => self.genre = None,
            Which::Download => {
                self.download = None;
                *ctx.download_wake
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner) = None;
                ctx.set_paused(true);
            }
        }
        ended
    }

    /// Starts the download stage, or tells the one that runs there are more songs (F11).
    fn start_downloads(&mut self, ctx: &Ctx, parts: &Parts) {
        if let Some(stage) = &self.download {
            stage.more();
            return;
        }
        let queue = Arc::new(DownloadQueue::new(
            ctx.store.clone(),
            Arc::clone(&ctx.changed),
            Arc::clone(&ctx.config),
        ));
        let job = Arc::clone(&parts.jobs.download);
        let stage = run_stage(
            queue,
            move |claimed| job(claimed),
            ctx.config.download_jobs.get(),
        );
        *ctx.download_wake
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(stage.waker());
        self.download = Some(stage);
        ctx.set_paused(false);
    }

    /// Pauses downloads: the jobs in hand are dropped and their songs are wanted again.
    async fn pause_downloads(&mut self, ctx: &Ctx) {
        if let Some(stage) = self.download.take() {
            drop(stage.abort().await);
        }
        *ctx.download_wake
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = None;
        ctx.set_paused(true);
    }
}

/// Keeps the players the store holds as current as the watched list. An eject offer ends when
/// its player is no longer in the list (F10).
async fn watch_players(ctx: Ctx, mut players: watch::Receiver<Arc<[Device]>>) {
    // The first pass only hands the list over: a player can go only once the list changes.
    let mut changed = false;
    loop {
        let list = players.borrow_and_update().to_vec();
        let kept = ctx
            .blocking(move |store| {
                let offered = store.state(&store.chosen_library()?, now_secs())?.eject;
                let gone = offered
                    .is_some_and(|offered| !list.iter().any(|device| device.id() == offered.id()));
                if changed && gone {
                    store.set_session(Session::Eject(None))?;
                }
                store.set_session(Session::Players(list))
            })
            .await;
        if let Err(info) = kept {
            ctx.notice(&info);
        }
        ctx.touch();
        if players.changed().await.is_err() {
            return;
        }
        changed = true;
    }
}

/// The tasks of the open forms, so closing a form can end them.
#[derive(Default)]
struct Forms {
    sign_in: Option<AbortHandle>,
    player: Option<AbortHandle>,
}

impl Forms {
    /// Ends the sign-in conversation that runs, if any.
    fn cancel(&mut self) {
        if let Some(task) = self.sign_in.take() {
            task.abort();
        }
    }
}

/// What the command loop does after a command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Flow {
    Go,
    Leave,
}

/// Everything the command loop keeps. Everything it spawns is in `tasks`, which aborts it when
/// this is dropped.
struct Pipeline {
    ctx: Ctx,
    parts: Parts,
    tasks: JoinSet<()>,
    stages: Stages,
    forms: Forms,
    running: HashMap<DestinationId, watch::Sender<bool>>,
    sync_ended: UnboundedSender<DestinationId>,
    sync_ends: UnboundedReceiver<DestinationId>,
    installed: UnboundedSender<Result<(), String>>,
    installs: UnboundedReceiver<Result<(), String>>,
    /// The start-up reconcile: whether it still runs and how it is told to stop.
    reconcile: Reconcile,
    /// The reconcile says so here when it has ended.
    reconciled: UnboundedReceiver<()>,
    /// Downloads were asked for while the reconcile ran; they start when it has ended.
    downloads_wanted: bool,
}

/// The start-up reconcile as the command loop keeps it.
struct Reconcile {
    running: bool,
    stop: Arc<AtomicBool>,
}

impl Drop for Pipeline {
    /// Whatever ends the pipeline, a reconcile that still reads files is told to stop.
    fn drop(&mut self) {
        self.reconcile.stop.store(true, Ordering::SeqCst);
    }
}

/// The command loop.
async fn run(ctx: Ctx, parts: Parts, mut commands: UnboundedReceiver<Command>) {
    let (sync_ended, sync_ends) = tokio::sync::mpsc::unbounded_channel::<DestinationId>();
    let (installed, installs) = tokio::sync::mpsc::unbounded_channel::<Result<(), String>>();
    let (reconcile_ended, reconciled) = tokio::sync::mpsc::unbounded_channel::<()>();
    let mut pipeline = Pipeline {
        ctx: ctx.clone(),
        tasks: JoinSet::new(),
        stages: Stages {
            genre: None,
            download: None,
        },
        forms: Forms::default(),
        running: HashMap::new(),
        sync_ended,
        sync_ends,
        installed,
        installs,
        reconcile: Reconcile {
            running: true,
            stop: Arc::new(AtomicBool::new(false)),
        },
        reconciled,
        downloads_wanted: false,
        parts,
    };
    pipeline.begin(reconcile_ended).await;
    loop {
        tokio::select! {
            command = commands.recv() => {
                let Some(command) = command else { return };
                if pipeline.command(command).await == Flow::Leave {
                    return;
                }
            }
            Some(_) = pipeline.tasks.join_next() => {}
            Some(result) = pipeline.installs.recv() => pipeline.installed(result),
            Some(id) = pipeline.sync_ends.recv() => pipeline.sync_ended(&id),
            Some(()) = pipeline.reconciled.recv() => pipeline.reconcile_ended(),
            ended = pipeline.stages.ended(&ctx) => {
                if let Err(info) = ended {
                    ctx.notice(&info);
                }
            }
        }
    }
}

impl Pipeline {
    /// Start (F11): the publisher and the players' watcher, the libraries and the tools check.
    /// The reconcile of the found libraries runs as a task; no stage works until it has ended,
    /// because it marks a song whose file it did not see as wanted again. Downloads are paused.
    async fn begin(&mut self, reconcile_ended: UnboundedSender<()>) {
        let ctx = self.ctx.clone();
        self.tasks
            .spawn(publish(ctx.clone(), self.parts.tuning.republish));
        self.tasks
            .spawn(watch_players(ctx.clone(), self.parts.players.clone()));
        ctx.touch();
        ctx.set_paused(true);
        let found = start_up(&ctx).await;
        ctx.set_tools(ToolsStatus {
            missing: ctx.outside.missing_tools(),
            install: None,
            installing: false,
        });
        let stop = Arc::clone(&self.reconcile.stop);
        self.tasks.spawn(async move {
            reconcile_libraries(&ctx, found, &stop).await;
            reconcile_ended.send(()).ok();
        });
    }

    /// The reconcile ended: the genre stage starts, and so do the downloads asked for meanwhile.
    fn reconcile_ended(&mut self) {
        self.reconcile.running = false;
        self.stages.genre = Some(run_stage(
            Arc::new(GenreQueue::new(
                self.ctx.store.clone(),
                Arc::clone(&self.ctx.changed),
            )),
            genre_job(
                Arc::clone(&self.parts.jobs.enrich),
                self.parts.tuning.genre_wait,
            ),
            1,
        ));
        if self.downloads_wanted {
            self.start_downloads();
        }
    }

    /// Starts the download stage; while the reconcile runs it is only remembered as asked for.
    fn start_downloads(&mut self) {
        self.downloads_wanted = true;
        if !self.reconcile.running {
            self.stages.start_downloads(&self.ctx, &self.parts);
        }
    }

    /// Does what the screen asked.
    async fn command(&mut self, command: Command) -> Flow {
        match command {
            Command::StartSourcesSync { .. }
            | Command::AddLinks(_)
            | Command::ResumeDownloads
            | Command::PauseDownloads
            | Command::ApplyReview(_)
            | Command::AskGenresAgain => self.work(command).await,
            Command::OpenSources
            | Command::ContinueSignIn
            | Command::ChooseImportPlayer(_)
            | Command::CancelSignIn
            | Command::CloseSources => self.sources_form(command),
            Command::OpenDestinations
            | Command::CloseDestinations
            | Command::ShowDestination(_)
            | Command::StartSyncOut
            | Command::StopSyncOut => self.destinations(command),
            Command::OpenReview(source) => {
                self.ctx.set_songs_open(Some(SongsOpen::Review(source)));
            }
            Command::OpenAttention => self.ctx.set_songs_open(Some(SongsOpen::Attention)),
            Command::CloseReview | Command::CloseAttention => self.ctx.set_songs_open(None),
            Command::ChooseLibrary(_) | Command::MakeLibrary(_) | Command::DismissNotice(_) => {
                self.small(command).await;
            }
            Command::Eject(device) => self.eject(device),
            Command::KeepMounted => self.ctx.session(Session::Eject(None)),
            Command::InstallTools => self.install_tools(),
            Command::Quit => {
                self.quit().await;
                return Flow::Leave;
            }
        }
        Flow::Go
    }

    /// The commands that start the stages or feed them.
    async fn work(&mut self, command: Command) {
        let ctx = self.ctx.clone();
        if command == Command::PauseDownloads {
            self.downloads_wanted = false;
            return self.stages.pause_downloads(&ctx).await;
        }
        if let Command::AskGenresAgain = command {
            let again = match chosen(&ctx).await {
                Ok(library) => {
                    ctx.blocking(move |store| store.ask_for_genres_again(&library))
                        .await
                }
                Err(info) => Err(info),
            };
            match again {
                Ok(()) => {
                    if let Some(genre) = &self.stages.genre {
                        genre.more();
                    }
                    ctx.touch();
                }
                Err(info) => ctx.notice(&info),
            }
            return;
        }
        if ready(&ctx).await.is_none() {
            return;
        }
        match command {
            Command::StartSourcesSync { ticked, import } => {
                self.start_downloads();
                self.tasks
                    .spawn(async move { sources_sync::start(&ctx, &ticked, import).await });
            }
            Command::AddLinks(links) => {
                self.start_downloads();
                self.tasks
                    .spawn(async move { sources_sync::add_links(&ctx, &links).await });
            }
            Command::ApplyReview(choices) => {
                apply_review(&ctx, choices).await;
                self.start_downloads();
            }
            _ => self.start_downloads(),
        }
    }

    /// The Sources form's commands.
    fn sources_form(&mut self, command: Command) {
        let ctx = self.ctx.clone();
        match command {
            Command::OpenSources => {
                self.forms.cancel();
                self.forms.sign_in = Some(self.tasks.spawn(async move {
                    forms::open_sources(&ctx).await;
                }));
            }
            Command::ContinueSignIn => {
                self.forms.cancel();
                self.forms.sign_in = Some(self.tasks.spawn(async move {
                    forms::continue_sign_in(&ctx).await;
                }));
            }
            Command::ChooseImportPlayer(player) => {
                if let Some(task) = self.forms.player.take() {
                    task.abort();
                }
                self.forms.player = Some(self.tasks.spawn(async move {
                    forms::choose_player(&ctx, player).await;
                }));
            }
            _ => {
                self.forms.cancel();
                if let Some(task) = self.forms.player.take() {
                    task.abort();
                }
                ctx.outside.drop_sign_in();
                ctx.set_sources_form(None);
            }
        }
    }

    /// The Destinations form's commands.
    fn destinations(&mut self, command: Command) {
        let ctx = self.ctx.clone();
        match command {
            Command::OpenDestinations => {
                self.tasks
                    .spawn(async move { forms::open_destinations(&ctx).await });
            }
            Command::CloseDestinations => {
                ctx.generation.fetch_add(1, Ordering::SeqCst);
                ctx.set_planned(None);
                ctx.set_destinations_form(None);
            }
            Command::ShowDestination(answer) => {
                self.tasks
                    .spawn(async move { destinations::show(&ctx, answer).await });
            }
            Command::StartSyncOut => self.start_sync_out(),
            _ => {
                for stop in self.running.values() {
                    stop.send_replace(true);
                }
            }
        }
    }

    /// Starts the planned sync out, one per destination at a time.
    fn start_sync_out(&mut self) {
        let ctx = self.ctx.clone();
        let Some(planned) = ctx.take_planned() else {
            return;
        };
        if self.running.contains_key(&planned.destination.id) {
            // The plan waits for the sync that runs to end.
            ctx.set_planned(Some(planned));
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
        self.tasks.spawn(async move {
            run_sync(args, stopped).await;
            drop(ended.send(id));
        });
    }

    /// A sync out ended.
    fn sync_ended(&mut self, id: &DestinationId) {
        self.running.remove(id);
        if self.running.is_empty() {
            self.ctx.set_sync_out_running(false);
        }
    }

    /// Choosing and making libraries, and dismissing a notice.
    async fn small(&self, command: Command) {
        let ctx = &self.ctx;
        match command {
            Command::MakeLibrary(name) => make_library(ctx, name).await,
            Command::ChooseLibrary(library) => {
                match ctx
                    .blocking(move |store| store.choose_library(&library))
                    .await
                {
                    Ok(()) => ctx.touch(),
                    Err(info) => ctx.notice(&info),
                }
            }
            Command::DismissNotice(id) => {
                match ctx.blocking(move |store| store.dismiss_notice(id)).await {
                    Ok(()) => ctx.touch(),
                    Err(info) => ctx.notice(&info),
                }
            }
            _ => {}
        }
    }

    /// Ejects a player: the offer is gone and an eject runs meanwhile.
    fn eject(&mut self, device: Device) {
        let ctx = self.ctx.clone();
        ctx.session(Session::Eject(None));
        ctx.session(Session::Ejecting(true));
        self.tasks.spawn(async move {
            if let Err(info) = ctx.outside.eject(&device).await {
                ctx.notice(&info);
            }
            ctx.session(Session::Ejecting(false));
        });
    }

    /// Installs the missing tools with mise (F13).
    fn install_tools(&mut self) {
        let ctx = self.ctx.clone();
        let status = ctx.tools();
        if status.missing.is_empty() || status.installing {
            return;
        }
        ctx.set_tools(ToolsStatus {
            installing: true,
            install: None,
            ..status.clone()
        });
        let installed = self.installed.clone();
        self.tasks.spawn(async move {
            let result = ctx.outside.install_tools(&status.missing).await;
            drop(installed.send(result));
        });
    }

    /// An install ended: how, is recorded. No look at the tools while a stage has a job in hand
    /// (F13).
    fn installed(&self, result: Result<(), String>) {
        let ctx = &self.ctx;
        let busy = !self.running.is_empty()
            || [&self.stages.genre, &self.stages.download]
                .iter()
                .any(|stage| stage.as_ref().is_some_and(|stage| stage.in_hand() > 0));
        let status = ctx.tools();
        let after = match result {
            Err(said) => ToolsStatus {
                installing: false,
                install: Some(InstallOutcome::Failed(said)),
                ..status
            },
            Ok(()) if busy => ToolsStatus {
                installing: false,
                install: Some(InstallOutcome::NotOnPathYet),
                ..status
            },
            Ok(()) => {
                let missing = ctx.outside.missing_tools();
                ToolsStatus {
                    install: (!missing.is_empty()).then_some(InstallOutcome::NotOnPathYet),
                    installing: false,
                    missing,
                }
            }
        };
        ctx.set_tools(after);
    }

    /// Leaving: downloads in hand are aborted and stay wanted, a sync out finishes the file in
    /// hand, then the last state is published.
    async fn quit(&mut self) {
        let ctx = self.ctx.clone();
        self.reconcile.stop.store(true, Ordering::SeqCst);
        self.stages.pause_downloads(&ctx).await;
        if let Some(genre) = self.stages.genre.take() {
            drop(genre.abort().await);
        }
        for stop in self.running.values() {
            stop.send_replace(true);
        }
        // Each sync out says so when it has ended; they are waited for here until all have.
        while !self.running.is_empty() {
            let Some(id) = self.sync_ends.recv().await else {
                break;
            };
            self.running.remove(&id);
        }
        ctx.set_sync_out_running(false);
        if let Some(last) = read_state(&ctx).await {
            ctx.state.send_replace(last);
        }
    }
}

/// Makes a library (F12): its folder, with a FAT-safe name, and its row in the store.
async fn make_library(ctx: &Ctx, name: String) {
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
    let found = {
        let mut found = ctx.found.lock().unwrap_or_else(PoisonError::into_inner);
        found.insert(id.clone());
        found.iter().cloned().collect::<Vec<_>>()
    };
    let saved = ctx
        .blocking(move |store| {
            store.save_library(&id, &name)?;
            store.set_session(Session::LibrariesFound(found))
        })
        .await;
    if let Err(info) = saved {
        ctx.notice(&info);
    }
    ctx.touch();
}

/// Applies the owner's choices for held songs (F8): each goes to the store, which wants the song
/// again with its route, or removes it.
async fn apply_review(ctx: &Ctx, choices: Vec<(SongId, ReviewChoice)>) {
    for (song, choice) in choices {
        if let Err(info) = ctx
            .blocking(move |store| store.decide(&song, &choice))
            .await
        {
            ctx.notice(&info);
        }
    }
    ctx.touch();
}

/// The chosen library when its folder was found; otherwise a notice says so and it is `None`.
async fn ready(ctx: &Ctx) -> Option<LibraryId> {
    match chosen(ctx).await {
        Ok(library) => ctx.library_found(&library).then_some(library),
        Err(info) => {
            ctx.notice(&info);
            None
        }
    }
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
    ctx.found
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .extend(found.iter().map(|(id, _)| id.clone()));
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
async fn reconcile_libraries(ctx: &Ctx, found: Vec<(LibraryId, Library)>, stop: &Arc<AtomicBool>) {
    for (id, library) in found {
        if stop.load(Ordering::SeqCst) {
            return;
        }
        let stop = Arc::clone(stop);
        let outside = Arc::clone(&ctx.outside);
        let outcome = ctx
            .blocking(move |store| reconcile(&store, outside.as_ref(), &library, &id, &stop))
            .await;
        if let Err(info) = outcome {
            ctx.notice(&info);
        }
        ctx.touch();
    }
}

/// Brings one library's rows in line with its files: tags are read only for files that are new
/// or changed (F14). When `stop` is set it returns at once without touching the store: a partial
/// list of the files seen would mark the unseen songs wanted or delete them.
fn reconcile(
    store: &Store,
    outside: &dyn Outside,
    library: &Library,
    id: &LibraryId,
    stop: &AtomicBool,
) -> Result<(), StoreError> {
    let known: HashMap<PathBuf, (u64, u64)> = store
        .known_files(id)?
        .into_iter()
        .map(|file| (file.path, (file.size, file.modified)))
        .collect();
    let Ok(files) = library_files(library) else {
        return Ok(());
    };
    let mut seen = Vec::new();
    for path in files {
        if stop.load(Ordering::SeqCst) {
            return Ok(());
        }
        let Ok(meta) = std::fs::metadata(&path) else {
            continue;
        };
        let size = meta.len();
        let modified = meta
            .modified()
            .ok()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |since| since.as_secs());
        // A file that is unchanged is not read again; one whose tags cannot be read is seen
        // without them, so a song already known for it keeps its row and no new row is made.
        let tags = if known.get(&path) == Some(&(size, modified)) {
            None
        } else {
            outside.read_file_tags(&path)
        };
        seen.push(SeenFile {
            path,
            size,
            modified,
            tags,
        });
    }
    if stop.load(Ordering::SeqCst) {
        return Ok(());
    }
    store.reconcile(id, library.root(), &seen)
}

/// Reads the whole state from the store on a blocking thread.
async fn read_state(ctx: &Ctx) -> Option<State> {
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
async fn publish(ctx: Ctx, republish: Duration) {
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

/// The library the screen is on.
pub(crate) async fn chosen(ctx: &Ctx) -> Result<LibraryId, ErrorInfo> {
    ctx.blocking(|store| store.chosen_library()).await
}
