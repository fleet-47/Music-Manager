//! The state value the home screen draws (F1, F11), checked through sdl-core's public types.

use std::path::Path;
use std::sync::Arc;

use sdl_core::{
    Destination, DestinationLine, DestinationsCard, DestinationsForm, LibraryId, LibrarySummary,
    ListChoice, SignInState, SourceCounts, SourceId, SourceKind, SourceLine, SourcesCard,
    SourcesForm, State,
};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn destination_line(songs_in_selection: u64, songs_there: u64) -> DestinationLine {
    DestinationLine {
        destination: Destination::folder(Path::new("/Users/me/Music-converted")),
        plugged_in: false,
        choice: sdl_core::DestinationChoice::default(),
        other_library: None,
        songs_in_selection,
        songs_there,
        free_bytes: None,
        size_bytes: None,
        last_sync: None,
        last_scan: None,
    }
}

fn liked_line(counts: SourceCounts) -> SourceLine {
    SourceLine {
        id: SourceId("liked-songs".into()),
        kind: SourceKind::Liked,
        name: "Liked Songs".into(),
        counts,
        last_sync: None,
        being_listed: false,
        listed: None,
    }
}

#[test]
fn the_sources_total_is_the_sum_of_its_four_counts() -> TestResult {
    // Worked example: the 2,117-song Liked Songs run, 2,053 + 7 + 3 + 54.
    let counts = SourceCounts {
        downloaded: 2053,
        held: 7,
        failed: 3,
        queued: 54,
    };
    let card = SourcesCard {
        counts,
        lines: vec![liked_line(counts)].into(),
        ..SourcesCard::default()
    };
    assert_eq!(card.total(), 2117);
    assert_eq!(
        card.lines
            .first()
            .ok_or("no Liked Songs line")?
            .counts
            .total(),
        2117
    );
    assert_eq!(SourcesCard::default().total(), 0);
    Ok(())
}

/// A state with one destination line, and what that line says is still to copy.
fn to_copy(songs_in_selection: u64, songs_there: u64) -> Result<u64, &'static str> {
    let state = State {
        destinations: DestinationsCard {
            lines: vec![destination_line(songs_in_selection, songs_there)].into(),
            ..DestinationsCard::default()
        },
        ..State::default()
    };
    state
        .destinations
        .lines
        .first()
        .map(DestinationLine::to_copy)
        .ok_or("no line")
}

#[test]
fn songs_still_to_copy_are_the_selection_less_the_songs_there() -> TestResult {
    assert_eq!(to_copy(10, 4)?, 6);
    assert_eq!(to_copy(10, 10)?, 0);
    Ok(())
}

#[test]
fn songs_still_to_copy_never_go_below_zero() -> TestResult {
    // The player holds 12 songs the selection does not name, beside the 10 it does.
    assert_eq!(to_copy(10, 12)?, 0);
    assert_eq!(to_copy(0, u64::MAX)?, 0);
    Ok(())
}

#[test]
fn a_new_state_is_empty_with_the_owners_library_chosen() {
    let state = State::default();
    assert_eq!(state.chosen, LibraryId::Own);
    assert!(state.libraries.is_empty() && state.players.is_empty());
    assert_eq!(state.sources.total(), 0);
    assert!(state.sources.lines.is_empty() && state.sources.in_hand.is_empty());
    assert!(!state.sources.downloads_paused);
    assert_eq!(state.library.total(), 0);
    assert_eq!(state.library.in_hand, None);
    assert!(state.destinations.lines.is_empty());
    assert_eq!(state.destinations.waiting_for_genre, 0);
    assert!(!state.destinations.sync_out_running);
    assert_eq!(state.tools.missing, vec![]);
    assert_eq!(state.tools.install, None);
    assert_eq!(state.sources_form, None);
    assert_eq!(state.destinations_form, None);
    assert_eq!(state.songs_open, None);
    assert_eq!(state.eject, None);
    assert_eq!(state.notices, vec![]);
}

#[test]
fn cloning_a_state_shares_its_lists() -> TestResult {
    let state = State {
        libraries: vec![LibrarySummary {
            id: LibraryId::Own,
            name: "Me".into(),
            songs: 2053,
            reachable: true,
        }]
        .into(),
        sources: SourcesCard {
            lines: vec![liked_line(SourceCounts::default())].into(),
            ..SourcesCard::default()
        },
        destinations: DestinationsCard {
            lines: vec![destination_line(10, 4)].into(),
            ..DestinationsCard::default()
        },
        sources_form: Some(SourcesForm {
            sign_in: SignInState::SignedIn,
            lists: vec![ListChoice {
                name: "Liked Songs".into(),
                id: "liked-songs".into(),
                count: 2117,
            }]
            .into(),
            folders: Vec::new().into(),
        }),
        destinations_form: Some(DestinationsForm {
            playlists: vec!["Road trip".to_owned()].into(),
            folders: vec!["Rock".to_owned()].into(),
            plan: None,
        }),
        ..State::default()
    };
    let copy = state.clone();
    assert!(Arc::ptr_eq(&state.libraries, &copy.libraries));
    assert!(Arc::ptr_eq(&state.sources.lines, &copy.sources.lines));
    assert!(Arc::ptr_eq(
        &state.destinations.lines,
        &copy.destinations.lines
    ));
    let form = state.sources_form.as_ref().ok_or("no Sources form")?;
    let copied = copy.sources_form.as_ref().ok_or("the clone lost it")?;
    assert!(Arc::ptr_eq(&form.lists, &copied.lists));
    let form = state
        .destinations_form
        .as_ref()
        .ok_or("no Destinations form")?;
    let copied = copy.destinations_form.as_ref().ok_or("the clone lost it")?;
    assert!(Arc::ptr_eq(&form.playlists, &copied.playlists));
    assert!(Arc::ptr_eq(&form.folders, &copied.folders));
    Ok(())
}

#[test]
fn the_songs_finished_in_the_last_five_minutes_are_the_last_five_counts() {
    // Worked by hand: oldest first, so the last five of 9, 1, 2, 3, 4, 5 are 1 + 2 + 3 + 4 + 5.
    let finished = sdl_core::Finished {
        per_minute: vec![9, 1, 2, 3, 4, 5].into(),
    };
    assert_eq!(finished.in_last_five_minutes(), 15);
    assert_eq!(sdl_core::Finished::default().in_last_five_minutes(), 0);
}
