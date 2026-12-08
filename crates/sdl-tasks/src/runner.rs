//! The runner (F11): the only thing the screen talks to. It receives commands, keeps the stages
//! alive and publishes the state, which is read from the store after every change. This file is
//! the command loop: each conversation lives in a module of its own.

mod ctx;
mod destinations_form;
mod eject;
mod sources_form;
mod stages;
mod start;
mod tools;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use futures::future::BoxFuture;
use sdl_core::{
    Claimed, Command, Config, ConfigError, Device, DownloadOutcome, ErrorInfo, PipelineHandle,
    State,
};
use sdl_devices::DevicesError;
use sdl_store::{SongsOpen, Store, StoreError};
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::sync::watch;
use tokio::task::{JoinHandle, JoinSet};

pub(crate) use ctx::{Ctx, chosen};
pub(crate) use sources_form::report_keychain;

use crate::intake::Intake;
use crate::outside::{Live, Outside};
use crate::queues::Enrich;
use crate::scan::{ReadTags, read_tags};
use destinations_form::Destinations;
use sources_form::Sources;
use stages::Stages;
use start::Scan;
use tools::Tools;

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
    pub(crate) fn live(config: &Config) -> Self {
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
    /// How the library scan at start reads one file's tags.
    pub read_tags: ReadTags,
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
            read_tags: Arc::new(read_tags),
        }
    }
}

impl Parts {
    /// The live parts for `config`: the store in the settings folder, which is also where the
    /// old settings files are imported from, the real outside world, and the players watched as
    /// they come and go.
    ///
    /// # Errors
    /// The settings folder is not known, the store cannot be opened, or the players cannot be
    /// watched.
    pub async fn live(config: Config) -> Result<Self, LiveError> {
        let folder = Config::path()?
            .parent()
            .map(std::path::Path::to_path_buf)
            .unwrap_or_default();
        let store = Store::open(&folder.join("sdl.db"))?;
        let outside = Arc::new(Live::new(&config.client_id));
        let mut parts = Self::new(config, store, outside);
        parts.config_dir = Some(folder);
        parts.players = sdl_devices::players().await?;
        Ok(parts)
    }
}

/// Why the live parts could not be made.
#[derive(Debug, thiserror::Error)]
pub enum LiveError {
    /// The settings folder is not known.
    #[error(transparent)]
    Config(#[from] ConfigError),
    /// The store could not be opened.
    #[error(transparent)]
    Store(#[from] StoreError),
    /// The players could not be watched.
    #[error(transparent)]
    Players(#[from] DevicesError),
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
        Ok(Self {
            task: tokio::spawn(run(parts, handle.state, handle.commands)),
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

/// What the command loop does after a command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Flow {
    Go,
    Leave,
}

/// Everything the command loop keeps. Everything it spawns is in `tasks`, which aborts it when
/// this is dropped; dropping `scan` stops a reconcile that still reads files.
struct Pipeline {
    ctx: Ctx,
    tasks: JoinSet<()>,
    scan: Scan,
    stages: Stages,
    sources: Sources,
    destinations: Destinations,
    tools: Tools,
}

/// The command loop.
async fn run(parts: Parts, state: watch::Sender<State>, mut commands: UnboundedReceiver<Command>) {
    let mut pipeline = Pipeline::begin(parts, state).await;
    let ctx = pipeline.ctx.clone();
    loop {
        tokio::select! {
            command = commands.recv() => {
                let Some(command) = command else { return };
                if pipeline.command(command).await == Flow::Leave {
                    return;
                }
            }
            Some(_) = pipeline.tasks.join_next() => {}
            Some(result) = pipeline.tools.next_installed() => {
                let busy = pipeline.destinations.busy() || pipeline.stages.busy();
                Tools::installed(&ctx, result, busy).await;
            }
            Some(id) = pipeline.destinations.next_ended() => pipeline.destinations.ended(&ctx, &id),
            Some(()) = pipeline.scan.ended() => pipeline.stages.scanned(&ctx),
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
    /// The reconcile of the found libraries runs as a task; no stage works until it has ended.
    /// Downloads are paused.
    async fn begin(parts: Parts, state: watch::Sender<State>) -> Self {
        let Parts {
            config,
            store,
            outside,
            jobs,
            players,
            tuning,
            read_tags,
            ..
        } = parts;
        let ctx = Ctx::new(store, config, outside, players.clone(), state);
        let mut tasks = JoinSet::new();
        tasks.spawn(ctx::publish(ctx.clone(), tuning.republish));
        tasks.spawn(eject::watch_players(ctx.clone(), players));
        ctx.touch();
        ctx.set_paused(true);
        let found = start::libraries(&ctx).await;
        Tools::check(&ctx);
        let scan = start::scan(&ctx, &mut tasks, found, read_tags);
        Self {
            ctx,
            tasks,
            scan,
            stages: Stages::new(jobs, tuning.genre_wait),
            sources: Sources::default(),
            destinations: Destinations::new(),
            tools: Tools::new(),
        }
    }

    /// Does what the screen asked.
    async fn command(&mut self, command: Command) -> Flow {
        let ctx = &self.ctx;
        match command {
            Command::StartSourcesSync { .. }
            | Command::AddLinks(_)
            | Command::ResumeDownloads
            | Command::PauseDownloads
            | Command::ApplyReview(_)
            | Command::AskGenresAgain => self.stages.command(ctx, &mut self.tasks, command).await,
            Command::OpenSources
            | Command::ContinueSignIn
            | Command::ChooseImportPlayer(_)
            | Command::CancelSignIn
            | Command::CloseSources => self.sources.command(ctx, &mut self.tasks, command),
            Command::OpenDestinations
            | Command::CloseDestinations
            | Command::ShowDestination(_)
            | Command::StartSyncOut
            | Command::StopSyncOut => self.destinations.command(ctx, &mut self.tasks, command),
            Command::OpenReview(source) => ctx.set_songs_open(Some(SongsOpen::Review(source))),
            Command::OpenAttention => ctx.set_songs_open(Some(SongsOpen::Attention)),
            Command::CloseReview | Command::CloseAttention => ctx.set_songs_open(None),
            Command::MakeLibrary(name) => start::make_library(ctx, name).await,
            Command::ChooseLibrary(library) => {
                let chosen = ctx
                    .blocking(move |store| store.choose_library(&library))
                    .await;
                answered(ctx, chosen);
            }
            Command::DismissNotice(id) => {
                let dismissed = ctx.blocking(move |store| store.dismiss_notice(id)).await;
                answered(ctx, dismissed);
            }
            Command::Eject(device) => eject::eject(ctx, &mut self.tasks, device),
            Command::KeepMounted => eject::keep_mounted(ctx),
            Command::InstallTools => self.tools.install(ctx, &mut self.tasks).await,
            Command::Quit => {
                self.quit().await;
                return Flow::Leave;
            }
        }
        Flow::Go
    }

    /// Leaving: downloads in hand are aborted and stay wanted, a sync out finishes the file in
    /// hand, then the last state is published.
    async fn quit(&mut self) {
        let ctx = self.ctx.clone();
        self.scan.stop();
        self.stages.stop(&ctx).await;
        self.destinations.stop(&ctx).await;
        if let Some(last) = ctx::read_state(&ctx).await {
            ctx.state.send_replace(last);
        }
    }
}

/// A small store change made: publish, or say why not.
fn answered(ctx: &Ctx, result: Result<(), ErrorInfo>) {
    match result {
        Ok(()) => ctx.touch(),
        Err(info) => ctx.notice(&info),
    }
}
