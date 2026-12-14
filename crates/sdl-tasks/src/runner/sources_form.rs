//! The Sources form's conversation (F4): the sign-in step, the lists to tick and the folders of
//! the player chosen to import from. Everything it knows goes into the store's session state.

use std::sync::Arc;

use sdl_core::{Command, Device, ErrorInfo, ListChoice, SignInState, SourceKind, SourcesForm};
use tokio::task::{AbortHandle, JoinSet};

use super::ctx::{Ctx, chosen};
use crate::outside::Resumed;

/// The tasks of the open Sources form, so closing it can end them.
#[derive(Default)]
pub(crate) struct Sources {
    sign_in: Option<AbortHandle>,
    player: Option<AbortHandle>,
}

impl Sources {
    /// The Sources form's commands: open, continue to the browser, choose a player, cancel or
    /// close.
    pub(crate) fn command(&mut self, ctx: &Ctx, tasks: &mut JoinSet<()>, command: Command) {
        let ctx = ctx.clone();
        match command {
            Command::OpenSources => {
                self.cancel();
                self.sign_in = Some(tasks.spawn(async move {
                    open_sources(&ctx).await;
                }));
            }
            Command::ContinueSignIn => {
                self.cancel();
                self.sign_in = Some(tasks.spawn(async move {
                    continue_sign_in(&ctx).await;
                }));
            }
            Command::ChooseImportPlayer(player) => {
                if let Some(task) = self.player.take() {
                    task.abort();
                }
                self.player = Some(tasks.spawn(async move {
                    choose_player(&ctx, player).await;
                }));
            }
            _ => {
                self.cancel();
                if let Some(task) = self.player.take() {
                    task.abort();
                }
                ctx.outside.drop_sign_in();
                ctx.set_sources_form(None);
            }
        }
    }

    /// Ends the sign-in conversation that runs, if any.
    fn cancel(&mut self) {
        if let Some(task) = self.sign_in.take() {
            task.abort();
        }
    }
}

/// Opens the form: the stored sign-in is tried, and once signed in the lists are fetched.
async fn open_sources(ctx: &Ctx) {
    ctx.set_sources_form(Some(SourcesForm {
        sign_in: SignInState::Checking,
        lists: Arc::from([]),
        folders: Arc::from([]),
    }));
    match ctx.outside.resume_sign_in().await {
        Ok(Resumed::SignedIn) => signed_in(ctx).await,
        Ok(Resumed::BrowserNeeded) => {
            ctx.update_sources_form(|form| form.sign_in = SignInState::NeedsBrowser);
        }
        Err(info) => {
            ctx.notice(&info);
            ctx.update_sources_form(|form| form.sign_in = SignInState::NeedsBrowser);
        }
    }
    report_keychain(ctx);
}

/// A secret-store failure is reported here and nowhere else (F4): one notice, and nothing stops.
pub(crate) fn report_keychain(ctx: &Ctx) {
    if let Some(reason) = ctx.outside.keychain_problem() {
        ctx.notice(&ErrorInfo {
            message: format!(
                "{} could not keep your sign-in: {reason}",
                sdl_spotify::SECRET_STORE
            ),
            advice: "Everything still works; you may be asked to sign in again next time."
                .to_owned(),
        });
    }
}

/// Continues to the browser sign-in: the browser opens and the answer is waited for.
async fn continue_sign_in(ctx: &Ctx) {
    ctx.update_sources_form(|form| form.sign_in = SignInState::WaitingForBrowser);
    let signed = match ctx.outside.begin_sign_in().await {
        Ok(()) => ctx.outside.finish_sign_in().await,
        Err(info) => Err(info),
    };
    match signed {
        Ok(()) => signed_in(ctx).await,
        Err(info) => {
            ctx.notice(&info);
            ctx.update_sources_form(|form| form.sign_in = SignInState::NeedsBrowser);
        }
    }
    report_keychain(ctx);
}

/// Signed in: the lists are fetched and put in the form. When they cannot be fetched the form
/// closes with the notice, so it never waits for lists that will not come.
async fn signed_in(ctx: &Ctx) {
    ctx.update_sources_form(|form| form.sign_in = SignInState::SignedIn);
    let mut lists = match ctx.outside.lists().await {
        Ok(lists) => lists,
        Err(info) => {
            ctx.notice(&info);
            ctx.set_sources_form(None);
            return;
        }
    };
    match saved_link_playlists(ctx).await {
        Ok(saved) => lists.extend(saved),
        Err(info) => ctx.notice(&info),
    }
    ctx.update_sources_form(|form| form.lists = lists.into());
}

/// Each saved link playlist of the chosen library, with its song count.
async fn saved_link_playlists(ctx: &Ctx) -> Result<Vec<ListChoice>, ErrorInfo> {
    let library = chosen(ctx).await?;
    ctx.blocking(move |store| {
        let mut lists = Vec::new();
        for info in store.sources(&library)? {
            if info.source.kind == SourceKind::LinkPlaylist {
                let count = store.source_songs(&library, &info.source.id)?.songs.len();
                lists.push(ListChoice {
                    name: info.source.name,
                    id: info.source.id.0,
                    count,
                });
            }
        }
        Ok(lists)
    })
    .await
}

/// The player chosen under Import from: its top-level folders go in the form.
async fn choose_player(ctx: &Ctx, player: Option<Device>) {
    let folders = match player {
        Some(player) => match ctx.outside.folders(&player).await {
            Ok(folders) => folders,
            Err(info) => {
                ctx.notice(&info);
                Vec::new()
            }
        },
        None => Vec::new(),
    };
    ctx.update_sources_form(|form| form.folders = folders.into());
}
