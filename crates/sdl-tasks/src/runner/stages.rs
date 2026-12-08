//! The stages the runner keeps (F11) and the commands that start or feed them. No stage works
//! until the start-up reconcile has ended, because it marks a song whose file it did not see as
//! wanted again: the genre stage starts then, and so do downloads asked for meanwhile.

use std::sync::{Arc, PoisonError};
use std::time::Duration;

use sdl_core::{Command, ErrorInfo, ReviewChoice, SongId};
use tokio::task::JoinSet;

use super::Jobs;
use super::ctx::{Ctx, chosen, ready};
use crate::queues::{DownloadQueue, GenreQueue, genre_job};
use crate::sources_sync;
use crate::stage::{Stage, run as run_stage};

/// The stages the runner keeps.
pub(crate) struct Stages {
    genre: Option<Stage>,
    download: Option<Stage>,
    jobs: Jobs,
    genre_wait: Duration,
    /// The start-up reconcile still runs.
    scanning: bool,
    /// Downloads were asked for while the reconcile ran; they start when it has ended.
    downloads_wanted: bool,
}

impl Stages {
    /// No stage yet: the genre stage starts when the reconcile has ended.
    pub(crate) const fn new(jobs: Jobs, genre_wait: Duration) -> Self {
        Self {
            genre: None,
            download: None,
            jobs,
            genre_wait,
            scanning: true,
            downloads_wanted: false,
        }
    }

    /// Waits for a stage to end by itself, which it does only with an error. A genre stage that
    /// ended is gone; a download stage that ended leaves downloads paused.
    pub(crate) async fn ended(&mut self, ctx: &Ctx) -> Result<(), ErrorInfo> {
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

    /// The reconcile ended: the genre stage starts, and so do the downloads asked for meanwhile.
    pub(crate) fn scanned(&mut self, ctx: &Ctx) {
        self.scanning = false;
        self.genre = Some(run_stage(
            Arc::new(GenreQueue::new(ctx.store.clone(), Arc::clone(&ctx.changed))),
            genre_job(Arc::clone(&self.jobs.enrich), self.genre_wait),
            1,
        ));
        if self.downloads_wanted {
            self.start_downloads(ctx);
        }
    }

    /// Whether a stage has a job in hand.
    pub(crate) fn busy(&self) -> bool {
        [&self.genre, &self.download]
            .iter()
            .any(|stage| stage.as_ref().is_some_and(|stage| stage.in_hand() > 0))
    }

    /// Leaving: downloads in hand are aborted and stay wanted, and the genre stage ends.
    pub(crate) async fn stop(&mut self, ctx: &Ctx) {
        self.pause_downloads(ctx).await;
        if let Some(genre) = self.genre.take() {
            drop(genre.abort().await);
        }
    }

    /// The commands that start the stages or feed them.
    pub(crate) async fn command(&mut self, ctx: &Ctx, tasks: &mut JoinSet<()>, command: Command) {
        let ctx = ctx.clone();
        if command == Command::PauseDownloads {
            self.downloads_wanted = false;
            return self.pause_downloads(&ctx).await;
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
                    if let Some(genre) = &self.genre {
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
                self.want_downloads(&ctx);
                tasks.spawn(async move { sources_sync::start(&ctx, &ticked, import).await });
            }
            Command::AddLinks(links) => {
                self.want_downloads(&ctx);
                tasks.spawn(async move { sources_sync::add_links(&ctx, &links).await });
            }
            Command::ApplyReview(choices) => {
                apply_review(&ctx, choices).await;
                self.want_downloads(&ctx);
            }
            _ => self.want_downloads(&ctx),
        }
    }

    /// Starts the download stage; while the reconcile runs it is only remembered as asked for.
    fn want_downloads(&mut self, ctx: &Ctx) {
        self.downloads_wanted = true;
        if !self.scanning {
            self.start_downloads(ctx);
        }
    }

    /// Starts the download stage, or tells the one that runs there are more songs (F11).
    fn start_downloads(&mut self, ctx: &Ctx) {
        if let Some(stage) = &self.download {
            stage.more();
            return;
        }
        let queue = Arc::new(DownloadQueue::new(
            ctx.store.clone(),
            Arc::clone(&ctx.changed),
            Arc::clone(&ctx.config),
        ));
        let job = Arc::clone(&self.jobs.download);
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
