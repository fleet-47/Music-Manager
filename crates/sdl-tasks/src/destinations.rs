//! The Destinations form's conversation (F10): what is on show is remembered, planned and
//! recorded, and the planned sync is started.

use std::sync::atomic::Ordering;

use sdl_core::{
    Destination, DestinationAnswer, DestinationChoice, DestinationKind, Device, ErrorInfo, Library,
    LibraryId, Place, PlanStatus, SongId,
};
use sdl_devices::{DestinationSync, SendPlaylist, SendSong, Target, plan};
use sdl_store::{DiskSpace, Holds, SongSelection, Store};

use crate::runner::{Ctx, chosen};
use crate::{failure, now_secs};

/// A sync that is planned and waits for Start.
pub(crate) struct Planned {
    pub(crate) sync: DestinationSync,
    pub(crate) destination: Destination,
    pub(crate) library: LibraryId,
    pub(crate) choice: DestinationChoice,
    pub(crate) space: Option<DiskSpace>,
    pub(crate) player: Option<Device>,
}

/// What is on show: planned on a blocking thread and put in the form. Nothing is saved until Start.
pub(crate) async fn show(ctx: &Ctx, answer: DestinationAnswer) {
    let generation = ctx
        .generation
        .fetch_add(1, Ordering::SeqCst)
        .saturating_add(1);
    ctx.set_planned(None);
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
    if ctx.generation.load(Ordering::SeqCst) != generation {
        return;
    }
    let summary = sync.summary().clone();
    ctx.set_planned(Some(Planned {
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
