//! The tools check as the runner keeps it (F13): which tools are missing at start, installing
//! them with mise, and looking again once an install has ended. The store holds the check; only
//! the command loop changes it, one step at a time.

use sdl_core::{InstallOutcome, ToolsStatus};
use sdl_store::Session;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};
use tokio::task::JoinSet;

use super::ctx::{Ctx, tools};

/// The installs that run; each says here how it ended.
pub(crate) struct Tools {
    installed: UnboundedSender<Result<(), String>>,
    installs: UnboundedReceiver<Result<(), String>>,
}

impl Tools {
    pub(crate) fn new() -> Self {
        let (installed, installs) = tokio::sync::mpsc::unbounded_channel::<Result<(), String>>();
        Self {
            installed,
            installs,
        }
    }

    /// Start: the missing tools are recorded.
    pub(crate) fn check(ctx: &Ctx) {
        ctx.session(Session::Tools(ToolsStatus {
            missing: ctx.outside.missing_tools(),
            install: None,
            installing: false,
        }));
    }

    /// Installs the missing tools with mise.
    pub(crate) async fn install(&self, ctx: &Ctx, tasks: &mut JoinSet<()>) {
        let ctx = ctx.clone();
        let Some(status) = tools(&ctx).await else {
            return;
        };
        if status.missing.is_empty() || status.installing {
            return;
        }
        ctx.session(Session::Tools(ToolsStatus {
            installing: true,
            install: None,
            ..status.clone()
        }));
        let installed = self.installed.clone();
        tasks.spawn(async move {
            let result = ctx.outside.install_tools(&status.missing).await;
            drop(installed.send(result));
        });
    }

    /// Waits until an install has ended and answers how.
    pub(crate) async fn next_installed(&mut self) -> Option<Result<(), String>> {
        self.installs.recv().await
    }

    /// An install ended: how, is recorded. No look at the tools while a stage has a job in hand
    /// (`busy`, F13).
    pub(crate) async fn installed(ctx: &Ctx, result: Result<(), String>, busy: bool) {
        let Some(status) = tools(ctx).await else {
            return;
        };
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
        ctx.session(Session::Tools(after));
    }
}
