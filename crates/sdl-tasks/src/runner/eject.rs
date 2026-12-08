//! Players and eject (F10): the store's players follow the watched list, an eject offer ends when
//! its player goes, and an eject runs as a task.

use std::sync::Arc;

use sdl_core::Device;
use sdl_store::Session;
use tokio::sync::watch;
use tokio::task::JoinSet;

use super::ctx::Ctx;
use crate::now_secs;

/// Ejects a player: the offer is gone and an eject runs meanwhile.
pub(crate) fn eject(ctx: &Ctx, tasks: &mut JoinSet<()>, device: Device) {
    let ctx = ctx.clone();
    ctx.session(Session::Eject(None));
    ctx.session(Session::Ejecting(true));
    tasks.spawn(async move {
        if let Err(info) = ctx.outside.eject(&device).await {
            ctx.notice(&info);
        }
        ctx.session(Session::Ejecting(false));
    });
}

/// Keeps the player mounted: the offer is gone.
pub(crate) fn keep_mounted(ctx: &Ctx) {
    ctx.session(Session::Eject(None));
}

/// Keeps the players the store holds as current as the watched list. An eject offer ends when
/// its player is no longer in the list (F10).
pub(crate) async fn watch_players(ctx: Ctx, mut players: watch::Receiver<Arc<[Device]>>) {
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
