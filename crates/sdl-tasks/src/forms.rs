//! The Sources form's conversation (F4): the sign-in step, the lists to tick and the folders of
//! the player chosen to import from. Everything it knows goes into the store's session state.

use std::sync::Arc;

use sdl_core::{DestinationsForm, Device, ListChoice, SignInState, SourceKind, SourcesForm};

use crate::outside::Resumed;
use crate::runner::{Ctx, chosen};

/// Opens the form: the stored sign-in is tried, and once signed in the lists are fetched.
pub(crate) async fn open_sources(ctx: &Ctx) {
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

/// A Keychain failure is reported here and nowhere else (F4): one notice, and nothing stops.
pub(crate) fn report_keychain(ctx: &Ctx) {
    if let Some(reason) = ctx.outside.keychain_problem() {
        ctx.notice(&sdl_core::ErrorInfo {
            message: format!("The Keychain could not keep your sign-in: {reason}"),
            advice: "Everything still works; you may be asked to sign in again next time."
                .to_owned(),
        });
    }
}

/// Continues to the browser sign-in: the browser opens and the answer is waited for.
pub(crate) async fn continue_sign_in(ctx: &Ctx) {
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
    ctx.remember_lists(lists.clone());
    match saved_link_playlists(ctx).await {
        Ok(saved) => lists.extend(saved),
        Err(info) => ctx.notice(&info),
    }
    ctx.update_sources_form(|form| form.lists = lists.into());
}

/// Each saved link playlist of the chosen library, with its song count.
async fn saved_link_playlists(ctx: &Ctx) -> Result<Vec<ListChoice>, sdl_core::ErrorInfo> {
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
pub(crate) async fn choose_player(ctx: &Ctx, player: Option<Device>) {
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

/// Opens the Destinations form: the chosen library's playlists, by file stem.
pub(crate) async fn open_destinations(ctx: &Ctx) {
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
async fn playlists_of_chosen(ctx: &Ctx) -> Result<Vec<String>, sdl_core::ErrorInfo> {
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
