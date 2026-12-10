//! Session state: what belongs to one run of the app (F14).

use std::sync::Arc;

use sdl_core::{
    Destination, DestinationChoice, DestinationsForm, Device, DownloadOutcome, ErrorInfo,
    InstallOutcome, ListChoice, PlanStatus, PlanSummary, SignInState, SongList, SourceId,
    SourcesForm, Stage, Tool, ToolsStatus,
};

use super::{NOW, OWN, TestResult, liked, list, nothing, song};
use crate::{Session, SongsOpen, Store};

fn player(name: &str, uuid: &str, mounted: bool) -> Device {
    Device {
        name: name.into(),
        mount_point: format!("/Volumes/{name}").into(),
        volume_uuid: Some(uuid.into()),
        free_bytes: 1_000,
        size_bytes: Some(2_000),
        disk_image: false,
        not_mounted: (!mounted).then(|| "disk4s2".to_owned()),
    }
}

#[test]
fn each_piece_of_session_state_is_set_shown_in_the_state_and_cleared() -> TestResult {
    let store = Store::open_in_memory()?;
    store.set_session(Session::LibrariesFound(vec![OWN]))?;
    list(&store, &OWN, &liked(), &[song("a")])?;
    let claimed = store.claim(Stage::Download, 1)?;
    let id = claimed.first().ok_or("nothing claimed")?.id.clone();
    store.settle_download(
        &id,
        &DownloadOutcome::Held {
            candidates: Vec::new(),
            reason: "no result matched".into(),
        },
        NOW,
    )?;

    let sources_form = SourcesForm {
        sign_in: SignInState::WaitingForBrowser,
        lists: Arc::from(vec![ListChoice {
            name: "Liked Songs".into(),
            id: "liked-songs".into(),
            count: 12,
        }]),
        folders: Arc::from(Vec::new()),
    };
    let plan = PlanSummary {
        files: 4,
        bytes: 400,
        estimated: true,
        already: 1,
        missing: 3,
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
        installing: false,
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

    let shown = store.state(&OWN, NOW)?;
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
    let Some(SongList::Review(review)) = store.state(&OWN, NOW)?.songs_open else {
        return Err("Review should be open".into());
    };
    assert!(nothing(&review), "no held song is named by that source");
    store.set_session(Session::SongsOpen(Some(SongsOpen::Attention)))?;
    let Some(SongList::Attention(attention)) = store.state(&OWN, NOW)?.songs_open else {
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
    let cleared = store.state(&OWN, NOW)?;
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
    store.remember_destination(&destination, &DestinationChoice::default(), None, None)?;
    assert!(!store.state(&OWN, NOW)?.destinations.lines[0].plugged_in);

    store.set_session(Session::Players(vec![snowsky]))?;
    let line = &store.state(&OWN, NOW)?.destinations.lines[0];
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
fn notices_are_numbered_oldest_first_and_dismissing_a_number_removes_only_that_notice() -> TestResult
{
    let store = Store::open_in_memory()?;
    store.add_notice(&notice("first"))?;
    store.add_notice(&notice("second"))?;
    store.add_notice(&notice("third"))?;
    let shown = |store: &Store| -> Result<Vec<(u64, String)>, crate::StoreError> {
        Ok(store
            .state(&OWN, NOW)?
            .notices
            .into_iter()
            .map(|notice| (notice.id, notice.info.message))
            .collect())
    };
    let numbered = |list: &[(u64, &str)]| -> Vec<(u64, String)> {
        list.iter()
            .map(|(id, message)| (*id, (*message).to_owned()))
            .collect()
    };
    assert_eq!(
        shown(&store)?,
        numbered(&[(1, "first"), (2, "second"), (3, "third")])
    );
    assert_eq!(
        store.state(&OWN, NOW)?.notices[0].info.advice,
        "Try again later."
    );

    store.dismiss_notice(2)?;
    assert_eq!(shown(&store)?, numbered(&[(1, "first"), (3, "third")]));
    store.dismiss_notice(2)?;
    store.dismiss_notice(99)?;
    assert_eq!(shown(&store)?, numbered(&[(1, "first"), (3, "third")]));
    store.add_notice(&notice("fourth"))?;
    assert_eq!(
        shown(&store)?,
        numbered(&[(1, "first"), (3, "third"), (4, "fourth")]),
        "a number is never given twice"
    );
    Ok(())
}

#[test]
fn session_state_is_not_durable() -> TestResult {
    let folder = tempfile::tempdir()?;
    let path = folder.path().join("sdl.db");
    let store = Store::open(&path)?;
    store.set_session(Session::LibrariesFound(vec![OWN]))?;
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
        installing: false,
    }))?;
    store.set_session(Session::SourcesForm(Some(SourcesForm {
        sign_in: SignInState::SignedIn,
        lists: Arc::from(Vec::new()),
        folders: Arc::from(Vec::new()),
    })))?;
    store.set_session(Session::DestinationsForm(Some(DestinationsForm {
        playlists: Arc::from(Vec::new()),
        folders: Arc::from(Vec::new()),
        plan: Some(PlanStatus::Working),
    })))?;
    store.add_notice(&notice("lost on exit"))?;
    drop(store);

    let reopened = Store::open(&path)?;
    let state = reopened.state(&OWN, NOW)?;
    assert_eq!(state.sources.total(), 2, "the songs are durable");
    assert!(nothing(&state.sources.in_hand));
    assert!(state.sources.lines.iter().all(|line| !line.being_listed));
    assert!(!state.sources.downloads_paused && !state.destinations.sync_out_running);
    assert!(state.sources_form.is_none() && state.destinations_form.is_none());
    assert!(state.songs_open.is_none() && state.eject.is_none());
    assert!(nothing(&state.players) && nothing(&state.notices));
    assert_eq!(state.tools, ToolsStatus::default());
    reopened.set_session(Session::LibrariesFound(vec![OWN]))?;
    assert_eq!(
        reopened.claim(Stage::Download, 5)?.len(),
        2,
        "nothing is in hand"
    );
    drop(listing);
    Ok(())
}

#[test]
fn the_pieces_of_the_third_run_are_set_read_back_and_gone_after_a_reopen() -> TestResult {
    let folder = tempfile::tempdir()?;
    let path = folder.path().join("sdl.db");
    let store = Store::open(&path)?;
    store.set_session(Session::Tools(ToolsStatus {
        missing: vec![Tool::Deno],
        install: None,
        installing: true,
    }))?;
    store.set_session(Session::Ejecting(true))?;
    store.set_session(Session::SourcesForm(Some(SourcesForm {
        sign_in: SignInState::Checking,
        lists: Arc::from(Vec::new()),
        folders: Arc::from(vec!["Music".to_owned(), "Podcasts".to_owned()]),
    })))?;

    let state = store.state(&OWN, NOW)?;
    assert!(state.tools.installing);
    assert!(state.ejecting);
    let form = state.sources_form.ok_or("the form is open")?;
    assert_eq!(form.sign_in, SignInState::Checking);
    assert_eq!(&*form.folders, ["Music", "Podcasts"]);

    drop(store);
    let reopened = Store::open(&path)?.state(&OWN, NOW)?;
    assert!(!reopened.tools.installing && !reopened.ejecting);
    assert!(reopened.sources_form.is_none());
    Ok(())
}

#[test]
fn an_open_form_is_changed_in_place_and_a_closed_form_stays_closed() -> TestResult {
    let store = Store::open_in_memory()?;
    store.update_sources_form(|form| form.sign_in = SignInState::SignedIn)?;
    store.update_destinations_form(|form| form.plan = Some(PlanStatus::Working))?;
    let state = store.state(&OWN, NOW)?;
    assert_eq!(
        state.sources_form, None,
        "a closed Sources form stays closed"
    );
    assert_eq!(
        state.destinations_form, None,
        "a closed Destinations form stays closed"
    );

    store.set_session(Session::SourcesForm(Some(SourcesForm {
        sign_in: SignInState::Checking,
        lists: Arc::from([]),
        folders: Arc::from(["Music".to_owned()]),
    })))?;
    store.set_session(Session::DestinationsForm(Some(DestinationsForm {
        playlists: Arc::from(["Mix".to_owned()]),
        folders: Arc::from([]),
        plan: None,
    })))?;
    store.update_sources_form(|form| form.sign_in = SignInState::SignedIn)?;
    store.update_destinations_form(|form| form.plan = Some(PlanStatus::Working))?;
    let state = store.state(&OWN, NOW)?;
    assert_eq!(
        state.sources_form,
        Some(SourcesForm {
            sign_in: SignInState::SignedIn,
            lists: Arc::from([]),
            folders: Arc::from(["Music".to_owned()]),
        })
    );
    assert_eq!(
        state.destinations_form,
        Some(DestinationsForm {
            playlists: Arc::from(["Mix".to_owned()]),
            folders: Arc::from([]),
            plan: Some(PlanStatus::Working),
        })
    );
    Ok(())
}

#[test]
fn a_sync_out_says_where_it_goes_how_far_it_has_got_and_what_it_has_in_hand() -> TestResult {
    let store = Store::open_in_memory()?;
    store.set_session(Session::LibrariesFound(vec![OWN]))?;
    list(&store, &OWN, &liked(), &[song("a"), song("b")])?;
    let ids: Vec<sdl_core::SongId> = store
        .claim(Stage::Download, 2)?
        .into_iter()
        .map(|claimed| claimed.id)
        .collect();
    let (a, b) = match ids.as_slice() {
        [a, b] => (a.clone(), b.clone()),
        _ => return Err("two songs".into()),
    };
    let out = Destination::folder(std::path::Path::new("/x/Out")).id;
    assert_eq!(store.state(&OWN, NOW)?.destinations.sync_out, None);
    store.begin_sync_out(&out, 2)?;
    let progress =
        |store: &Store| -> Result<sdl_core::SyncOutProgress, Box<dyn std::error::Error>> {
            store
                .state(&OWN, NOW)?
                .destinations
                .sync_out
                .ok_or_else(|| "no progress".into())
        };
    let begun = progress(&store)?;
    assert_eq!(
        (begun.destination, begun.done, begun.total),
        (out.clone(), 0, 2)
    );
    assert!(nothing(&begun.in_hand));
    store.sync_out_take(&[a.clone(), b.clone()])?;
    let titles: Vec<String> = progress(&store)?
        .in_hand
        .into_iter()
        .map(|song| song.title)
        .collect();
    assert_eq!(titles, vec!["Song a".to_owned(), "Song b".to_owned()]);
    // One back to wait, one settled.
    store.sync_out_put_back(&b)?;
    store.sync_out_settle(&a)?;
    let later = progress(&store)?;
    assert_eq!(later.done, 1);
    assert!(nothing(&later.in_hand));
    store.end_sync_out()?;
    assert_eq!(store.state(&OWN, NOW)?.destinations.sync_out, None);
    Ok(())
}

#[test]
fn reading_the_library_at_start_shows_on_the_library_card() -> TestResult {
    let store = Store::open_in_memory()?;
    assert!(!store.state(&OWN, NOW)?.library.reading);
    store.set_session(Session::ReadingLibrary(true))?;
    assert!(store.state(&OWN, NOW)?.library.reading);
    store.set_session(Session::ReadingLibrary(false))?;
    assert!(!store.state(&OWN, NOW)?.library.reading);
    Ok(())
}

#[test]
fn a_notice_keeps_its_kind() -> TestResult {
    let store = Store::open_in_memory()?;
    let info = ErrorInfo {
        message: "Spotify's rate limit was reached.".into(),
        advice: "Wait 5 min, then sync again.".into(),
    };
    store.add_notice_of(sdl_core::NoticeKind::RateLimit, &info)?;
    store.add_notice(&info)?;
    let kinds: Vec<sdl_core::NoticeKind> = store
        .state(&OWN, NOW)?
        .notices
        .iter()
        .map(|notice| notice.kind)
        .collect();
    assert_eq!(
        kinds,
        vec![
            sdl_core::NoticeKind::RateLimit,
            sdl_core::NoticeKind::Problem
        ]
    );
    Ok(())
}
