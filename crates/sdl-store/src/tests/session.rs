//! Session state: what belongs to one run of the app (F14).

use std::sync::Arc;

use sdl_core::{
    Destination, DestinationChoice, DestinationsForm, Device, DownloadOutcome, ErrorInfo,
    InstallOutcome, ListChoice, PlanStatus, PlanSummary, SignInState, SongList, SourceId,
    SourcesForm, Stage, Tool, ToolsStatus,
};

use super::{OWN, TestResult, liked, list, nothing, song};
use crate::{Session, SongsOpen, Store};

fn player(name: &str, uuid: &str, mounted: bool) -> Device {
    Device {
        name: name.into(),
        mount_point: format!("/Volumes/{name}").into(),
        volume_uuid: Some(uuid.into()),
        free_bytes: 1_000,
        disk_image: false,
        not_mounted: (!mounted).then(|| "disk4s2".to_owned()),
    }
}

#[test]
fn each_piece_of_session_state_is_set_shown_in_the_state_and_cleared() -> TestResult {
    let store = Store::open_in_memory()?;
    list(&store, &OWN, &liked(), &[song("a")])?;
    let claimed = store.claim(Stage::Download, 1)?;
    let id = claimed.first().ok_or("nothing claimed")?.id.clone();
    store.settle_download(
        &id,
        &DownloadOutcome::Held {
            candidates: Vec::new(),
            reason: "no result matched".into(),
        },
    )?;

    let sources_form = SourcesForm {
        sign_in: SignInState::WaitingForBrowser,
        lists: Arc::from(vec![ListChoice {
            name: "Liked Songs".into(),
            id: "liked-songs".into(),
            count: 12,
        }]),
    };
    let plan = PlanSummary {
        files: 4,
        bytes: 400,
        estimated: true,
        already: 1,
        free_bytes: Some(900),
        refusal: Some("nothing to write".into()),
    };
    let destinations_form = DestinationsForm {
        playlists: Arc::from(vec!["Mix".to_owned()]),
        folders: Arc::from(vec!["Music".to_owned(), "Podcasts".to_owned()]),
        plan: Some(PlanStatus::Ready(plan)),
    };
    let tools = ToolsStatus {
        missing: vec![Tool::YtDlp, Tool::Deno],
        install: Some(InstallOutcome::Failed("mise said no".into())),
    };
    let snowsky = player("SNOWSKY", "UUID-1", true);
    let other = player("OTHER", "UUID-2", false);

    store.set_session(Session::DownloadsPaused(true))?;
    store.set_session(Session::SourcesForm(Some(sources_form.clone())))?;
    store.set_session(Session::DestinationsForm(Some(destinations_form.clone())))?;
    store.set_session(Session::SongsOpen(Some(SongsOpen::Review(None))))?;
    store.set_session(Session::Eject(Some(snowsky.clone())))?;
    store.set_session(Session::Players(vec![snowsky.clone(), other.clone()]))?;
    store.set_session(Session::Tools(tools.clone()))?;
    store.set_session(Session::SyncOutRunning(true))?;

    let shown = store.state(&OWN)?;
    assert!(shown.sources.downloads_paused);
    assert_eq!(shown.sources_form, Some(sources_form));
    assert_eq!(shown.destinations_form, Some(destinations_form));
    assert_eq!(shown.eject, Some(snowsky.clone()));
    assert_eq!(*shown.players, [snowsky.clone(), other]);
    assert_eq!(shown.tools, tools);
    assert!(shown.destinations.sync_out_running);
    let Some(SongList::Review(review)) = &shown.songs_open else {
        return Err("Review should be open".into());
    };
    assert_eq!(review.len(), 1);

    store.set_session(Session::SongsOpen(Some(SongsOpen::Review(Some(SourceId(
        "nope".into(),
    ))))))?;
    let Some(SongList::Review(review)) = store.state(&OWN)?.songs_open else {
        return Err("Review should be open".into());
    };
    assert!(nothing(&review), "no held song is named by that source");
    store.set_session(Session::SongsOpen(Some(SongsOpen::Attention)))?;
    let Some(SongList::Attention(attention)) = store.state(&OWN)?.songs_open else {
        return Err("the attention list should be open".into());
    };
    assert_eq!(attention.len(), 1);

    store.set_session(Session::DownloadsPaused(false))?;
    store.set_session(Session::SourcesForm(None))?;
    store.set_session(Session::DestinationsForm(None))?;
    store.set_session(Session::SongsOpen(None))?;
    store.set_session(Session::Eject(None))?;
    store.set_session(Session::Players(Vec::new()))?;
    store.set_session(Session::Tools(ToolsStatus::default()))?;
    store.set_session(Session::SyncOutRunning(false))?;
    let cleared = store.state(&OWN)?;
    assert!(!cleared.sources.downloads_paused && !cleared.destinations.sync_out_running);
    assert!(cleared.sources_form.is_none() && cleared.destinations_form.is_none());
    assert!(cleared.songs_open.is_none() && cleared.eject.is_none());
    assert!(nothing(&cleared.players));
    assert_eq!(cleared.tools, ToolsStatus::default());
    Ok(())
}

#[test]
fn a_remembered_player_is_plugged_in_while_it_is_seen() -> TestResult {
    let store = Store::open_in_memory()?;
    let snowsky = player("SNOWSKY", "UUID-1", true);
    let destination = Destination::player(&snowsky);
    store.remember_destination(&destination, &DestinationChoice::default(), None)?;
    assert!(!store.state(&OWN)?.destinations.lines[0].plugged_in);

    store.set_session(Session::Players(vec![snowsky]))?;
    let line = &store.state(&OWN)?.destinations.lines[0];
    assert!(line.plugged_in);
    assert_eq!(line.free_bytes, Some(1_000));
    Ok(())
}

fn notice(message: &str) -> ErrorInfo {
    ErrorInfo {
        message: message.into(),
        advice: "Try again later.".into(),
    }
}

#[test]
fn notices_show_oldest_first_and_dismissing_removes_only_the_oldest() -> TestResult {
    let store = Store::open_in_memory()?;
    store.add_notice(&notice("first"))?;
    store.add_notice(&notice("second"))?;
    store.add_notice(&notice("third"))?;
    let shown = |store: &Store| -> Result<Vec<String>, crate::StoreError> {
        Ok(store
            .state(&OWN)?
            .notices
            .into_iter()
            .map(|notice| notice.message)
            .collect())
    };
    assert_eq!(shown(&store)?, ["first", "second", "third"]);
    assert_eq!(store.state(&OWN)?.notices[0].advice, "Try again later.");

    store.dismiss_notice()?;
    assert_eq!(shown(&store)?, ["second", "third"]);
    Ok(())
}

#[test]
fn session_state_is_not_durable() -> TestResult {
    let folder = tempfile::tempdir()?;
    let path = folder.path().join("sdl.db");
    let store = Store::open(&path)?;
    list(&store, &OWN, &liked(), &[song("a"), song("b")])?;
    let claimed = store.claim(Stage::Download, 1)?;
    assert_eq!(claimed.len(), 1);
    let listing = store.begin_listing(&OWN, &liked())?;
    store.set_session(Session::DownloadsPaused(true))?;
    store.set_session(Session::SyncOutRunning(true))?;
    store.set_session(Session::SongsOpen(Some(SongsOpen::Attention)))?;
    store.set_session(Session::Eject(Some(player("SNOWSKY", "UUID-1", true))))?;
    store.set_session(Session::Players(vec![player("SNOWSKY", "UUID-1", true)]))?;
    store.set_session(Session::Tools(ToolsStatus {
        missing: vec![Tool::Ffmpeg],
        install: None,
    }))?;
    store.set_session(Session::SourcesForm(Some(SourcesForm {
        sign_in: SignInState::SignedIn,
        lists: Arc::from(Vec::new()),
    })))?;
    store.set_session(Session::DestinationsForm(Some(DestinationsForm {
        playlists: Arc::from(Vec::new()),
        folders: Arc::from(Vec::new()),
        plan: Some(PlanStatus::Working),
    })))?;
    store.add_notice(&notice("lost on exit"))?;
    drop(store);

    let reopened = Store::open(&path)?;
    let state = reopened.state(&OWN)?;
    assert_eq!(state.sources.total(), 2, "the songs are durable");
    assert!(nothing(&state.sources.in_hand));
    assert!(state.sources.lines.iter().all(|line| !line.being_listed));
    assert!(!state.sources.downloads_paused && !state.destinations.sync_out_running);
    assert!(state.sources_form.is_none() && state.destinations_form.is_none());
    assert!(state.songs_open.is_none() && state.eject.is_none());
    assert!(nothing(&state.players) && nothing(&state.notices));
    assert_eq!(state.tools, ToolsStatus::default());
    assert_eq!(
        reopened.claim(Stage::Download, 5)?.len(),
        2,
        "nothing is in hand"
    );
    drop(listing);
    Ok(())
}
