//! A sync out on the Destinations card: Start moves the keyboard to the destination started, so
//! the card's head is that destination's.

use std::path::{Path, PathBuf};
use std::time::Instant;

use crossterm::event::KeyCode;
use sdl::app::{App, Cmd, Msg};
use sdl_core::{
    Command, Destination, DestinationLine, DestinationsCard, DestinationsForm, Device, PlanStatus,
    PlanSummary, State,
};

use crate::Test;
use crate::support::{app_with, draw, press, shows};

fn snowsky() -> Device {
    Device {
        name: "SNOWSKY".to_owned(),
        mount_point: PathBuf::from("/Volumes/SNOWSKY"),
        volume_uuid: Some("U-1".to_owned()),
        free_bytes: 22_800_000_000,
        size_bytes: None,
        disk_image: false,
        not_mounted: None,
    }
}

fn line(destination: Destination, plugged_in: bool) -> DestinationLine {
    DestinationLine {
        destination,
        plugged_in,
        choice: sdl_core::DestinationChoice::default(),
        other_library: None,
        songs_in_selection: 2_053,
        songs_there: 1_792,
        free_bytes: None,
        size_bytes: None,
        last_sync: None,
        last_scan: None,
    }
}

fn state(form: bool) -> State {
    State {
        players: vec![snowsky()].into(),
        destinations: DestinationsCard {
            lines: vec![
                line(Destination::player(&snowsky()), true),
                line(Destination::folder(Path::new("/Users/x/Out")), false),
            ]
            .into(),
            ..DestinationsCard::default()
        },
        destinations_form: form.then(|| DestinationsForm {
            playlists: Vec::new().into(),
            folders: Vec::new().into(),
            plan: Some(PlanStatus::Ready(PlanSummary {
                files: 261,
                bytes: 1,
                estimated: false,
                already: 0,
                missing: 0,
                free_bytes: None,
                refusal: None,
            })),
        }),
        ..State::default()
    }
}

fn arrive(app: &mut App, state: State) -> Vec<Cmd> {
    app.update(Msg::State(Box::new(state)), Instant::now())
}

#[test]
fn start_moves_the_keyboard_to_the_destination_started() -> Test {
    let mut app = app_with(120, 40, state(false));
    let _ = press(&mut app, KeyCode::Left);
    let _ = press(&mut app, KeyCode::Enter);
    let _ = arrive(&mut app, state(true));
    // The form opens on Start; Tab twice comes round to the destination.
    let _ = press(&mut app, KeyCode::Tab);
    let _ = press(&mut app, KeyCode::Tab);
    let _ = press(&mut app, KeyCode::Enter);
    let _ = press(&mut app, KeyCode::Down);
    let chose = press(&mut app, KeyCode::Enter);
    assert!(
        matches!(
            chose.as_slice(),
            [Cmd::Send(Command::ShowDestination(answer))] if answer.destination.name == "Out"
        ),
        "{chose:?}"
    );
    let _ = press(&mut app, KeyCode::BackTab);
    let _ = press(&mut app, KeyCode::BackTab);
    assert_eq!(
        press(&mut app, KeyCode::Enter),
        vec![Cmd::Send(Command::StartSyncOut)]
    );
    let _ = arrive(&mut app, state(false));
    let lines = draw(&mut app)?;
    assert!(shows(&lines, "› ▸ Out"), "{lines:#?}");
    Ok(())
}

#[test]
fn the_form_opens_on_start_for_the_line_the_keyboard_is_on() {
    let mut app = app_with(120, 40, state(false));
    let _ = press(&mut app, KeyCode::Left);
    let _ = press(&mut app, KeyCode::Enter);
    let _ = arrive(&mut app, state(true));
    // Enter, Enter: open and start.
    assert_eq!(
        press(&mut app, KeyCode::Enter),
        vec![Cmd::Send(Command::StartSyncOut)]
    );
}

#[test]
fn a_sync_out_shows_where_it_copies_how_far_it_has_got_and_the_song_in_hand() -> Test {
    let mut syncing = state(false);
    syncing.destinations.sync_out_running = true;
    syncing.destinations.sync_out = Some(sdl_core::SyncOutProgress {
        destination: Destination::folder(Path::new("/Users/x/Out")).id,
        done: 37,
        total: 261,
        in_hand: vec![crate::support::song("Heart of Glass", "Blondie")],
    });
    // The keyboard is on SNOWSKY; the head follows the destination the sync copies to.
    let lines = draw(&mut app_with(120, 40, syncing))?;
    let card: Vec<String> = lines
        .iter()
        .map(|row| row.chars().skip(75).collect())
        .collect();
    assert!(shows(&card, "/ 2,053 on Out"), "{card:#?}");
    assert!(shows(&card, "Copying to Out · 37 of 261"), "{card:#?}");
    assert!(shows(&card, "♪ Heart of Glass · Blondie"), "{card:#?}");
    // The line copied to has the spinner in place of the songs to copy.
    let out = crate::support::row_of(&card, "▸ Out").ok_or(format!("{card:#?}"))?;
    assert!(!card[out].contains('⧗'), "{card:#?}");
    assert!(
        card[out]
            .chars()
            .any(|c| ('\u{2800}'..='\u{28ff}').contains(&c)),
        "{card:#?}"
    );
    Ok(())
}
