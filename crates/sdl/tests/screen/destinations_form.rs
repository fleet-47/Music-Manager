use std::path::{Path, PathBuf};
use std::time::Instant;

use crossterm::event::KeyCode;
use sdl::app::{App, Cmd, Msg};
use sdl_core::{
    Command, Destination, DestinationAnswer, DestinationChoice, DestinationLine, DestinationsCard,
    DestinationsForm, Device, Format, PlanStatus, PlanSummary, Quality, Selection, State,
};

use crate::Test;
use crate::support::{app_with, draw, press, shows};

fn device(name: &str, not_mounted: Option<&str>) -> Device {
    Device {
        name: name.to_owned(),
        mount_point: PathBuf::from(format!("/Volumes/{name}")),
        volume_uuid: Some(format!("U-{name}")),
        free_bytes: 22_800_000_000,
        size_bytes: None,
        disk_image: false,
        not_mounted: not_mounted.map(str::to_owned),
    }
}

fn line(destination: Destination, plugged_in: bool, format: Option<Format>) -> DestinationLine {
    DestinationLine {
        destination,
        plugged_in,
        choice: sdl_core::DestinationChoice {
            format,
            ..sdl_core::DestinationChoice::default()
        },
        other_library: None,
        songs_in_selection: 2_053,
        songs_there: 1_792,
        free_bytes: None,
        size_bytes: None,
        last_sync: None,
        last_scan: None,
    }
}

fn state(plan: Option<PlanStatus>, form: bool) -> State {
    let snowsky = device("SNOWSKY", None);
    State {
        players: vec![snowsky.clone(), device("Walkman", Some("disk4s2"))].into(),
        destinations: DestinationsCard {
            lines: vec![
                line(Destination::player(&snowsky), true, Some(Format::Mp3)),
                line(
                    Destination::folder(Path::new("/Users/x/Music-converted")),
                    false,
                    None,
                ),
            ]
            .into(),
            ..DestinationsCard::default()
        },
        destinations_form: form.then(|| DestinationsForm {
            playlists: vec!["Gym".to_owned(), "Road trip".to_owned()].into(),
            folders: Vec::new().into(),
            plan,
        }),
        ..State::default()
    }
}

fn arrive(app: &mut App, state: State) -> Vec<Cmd> {
    app.update(Msg::State(Box::new(state)), Instant::now())
}

fn show(destination: Destination, format: Option<Format>) -> Vec<Cmd> {
    vec![Cmd::Send(Command::ShowDestination(DestinationAnswer {
        destination,
        choice: DestinationChoice {
            what: Selection {
                whole_library: true,
                playlists: Vec::new(),
            },
            format,
            quality: Quality::High,
            keep_cover: true,
        },
    }))]
}

fn plan(bytes: u64, refusal: Option<&str>, missing: usize) -> PlanStatus {
    PlanStatus::Ready(PlanSummary {
        files: 261,
        bytes,
        estimated: true,
        already: 1_792,
        missing,
        free_bytes: Some(22_800_000_000),
        refusal: refusal.map(str::to_owned),
    })
}

#[test]
fn the_destinations_form_is_described_from_the_state_and_sends_what_is_on_show() -> Test {
    let snowsky = Destination::player(&device("SNOWSKY", None));
    let mut app = app_with(120, 50, state(None, false));
    // Enter on Destinations asks for the form.
    let _ = press(&mut app, KeyCode::Tab);
    let _ = press(&mut app, KeyCode::Tab);
    assert_eq!(
        press(&mut app, KeyCode::Enter),
        vec![Cmd::Send(Command::OpenDestinations)]
    );

    // The form is there: the destination on show is sent, and the plan is being worked out.
    let working = state(Some(PlanStatus::Working), true);
    assert_eq!(
        arrive(&mut app, working),
        show(snowsky.clone(), Some(Format::Mp3))
    );
    // The form opens on Start; Tab twice comes round to the destination. The dropdown lists
    // mounted players with their free space, players not mounted, remembered folders and a new
    // folder.
    let _ = press(&mut app, KeyCode::Tab);
    let _ = press(&mut app, KeyCode::Tab);
    let _ = press(&mut app, KeyCode::Enter);
    let lines = draw(&mut app)?;
    for text in [
        "SNOWSKY",
        "22.8 GB free",
        "Walkman (not mounted)",
        "Music-converted",
        "New folder…",
    ] {
        assert!(shows(&lines, text), "{text}: {lines:#?}");
    }
    let _ = press(&mut app, KeyCode::Esc);
    let lines = draw(&mut app)?;
    for text in [
        "SNOWSKY",
        "Whole library",
        "Gym",
        "Road trip",
        "As is",
        "MP3",
        "M4A",
        "High (about 190 kbps)",
        "Keep cover art",
        "must support",
    ] {
        assert!(shows(&lines, text), "{text}: {lines:#?}");
    }

    // A change is sent with what is on show: As is takes Quality and cover art away.
    let _ = press(&mut app, KeyCode::Tab);
    let _ = press(&mut app, KeyCode::Tab);
    assert_eq!(press(&mut app, KeyCode::Up), show(snowsky.clone(), None));
    let lines = draw(&mut app)?;
    assert!(!shows(&lines, "Keep cover art"), "{lines:#?}");

    // The plan gives the summary; Start sends start.
    let _ = arrive(&mut app, state(Some(plan(1_200_000_000, None, 0)), true));
    let lines = draw(&mut app)?;
    // The summary wraps, so it is read across its rows.
    assert!(
        shows(
            &lines,
            "261 files, about 1.2 GB to copy · 1,792 already there · 22.8 GB free"
        ),
        "{lines:#?}"
    );
    assert_eq!(
        press(&mut app, KeyCode::Enter),
        vec![Cmd::Send(Command::StartSyncOut)]
    );
    assert!(!shows(&draw(&mut app)?, "Whole library"));

    // Start is unavailable when it does not fit, or is refused.
    for (bytes, refusal) in [
        (30_000_000_000, None),
        (0, Some("That folder is inside your music.")),
    ] {
        let mut app = app_with(120, 50, state(None, false));
        let _ = press(&mut app, KeyCode::Tab);
        let _ = press(&mut app, KeyCode::Tab);
        let _ = press(&mut app, KeyCode::Enter);
        let _ = arrive(&mut app, state(Some(plan(bytes, refusal, 0)), true));
        let lines = draw(&mut app)?;
        if let Some(refusal) = refusal {
            assert!(shows(&lines, refusal), "{lines:#?}");
        }
        // The form opened on Start, which does nothing.
        assert_eq!(press(&mut app, KeyCode::Enter), Vec::new());
        // Closing the form sends close.
        assert_eq!(
            press(&mut app, KeyCode::Esc),
            vec![Cmd::Send(Command::CloseDestinations)]
        );
    }
    Ok(())
}

#[test]
fn the_form_opens_with_the_lines_remembered_choices_and_says_when_another_library_will_be_merged()
-> Test {
    let snowsky = device("SNOWSKY", None);
    let remembered = DestinationChoice {
        what: Selection {
            whole_library: false,
            playlists: vec!["Gym".to_owned()],
        },
        format: Some(Format::M4a),
        quality: Quality::Small,
        keep_cover: false,
    };
    let mut remembering = state(Some(PlanStatus::Working), true);
    remembering.destinations.lines = vec![DestinationLine {
        choice: remembered.clone(),
        other_library: Some("Sam".to_owned()),
        ..line(Destination::player(&snowsky), true, None)
    }]
    .into();
    let mut app = app_with(120, 50, state(None, false));
    let mut closed = remembering.clone();
    closed.destinations_form = None;
    let _ = arrive(&mut app, closed);
    let _ = press(&mut app, KeyCode::Tab);
    let _ = press(&mut app, KeyCode::Tab);
    let _ = press(&mut app, KeyCode::Enter);
    // What is on show, and so what Start syncs, is the remembered choice, not the whole library.
    assert_eq!(
        arrive(&mut app, remembering),
        vec![Cmd::Send(Command::ShowDestination(DestinationAnswer {
            destination: Destination::player(&snowsky),
            choice: remembered,
        }))]
    );
    let lines = draw(&mut app)?;
    assert!(shows(&lines, "will be merged"), "{lines:#?}");
    assert!(shows(&lines, "Sam"), "{lines:#?}");

    // A line that names no other library has no such note.
    let mut app = app_with(120, 50, state(None, false));
    let _ = press(&mut app, KeyCode::Tab);
    let _ = press(&mut app, KeyCode::Tab);
    let _ = press(&mut app, KeyCode::Enter);
    let _ = arrive(&mut app, state(Some(PlanStatus::Working), true));
    assert!(!shows(&draw(&mut app)?, "will be merged"));
    Ok(())
}

#[test]
fn the_summary_counts_the_files_not_found_in_the_library_only_when_there_are_some() -> Test {
    let mut app = app_with(120, 50, state(None, false));
    let _ = press(&mut app, KeyCode::Tab);
    let _ = press(&mut app, KeyCode::Tab);
    let _ = press(&mut app, KeyCode::Enter);

    let _ = arrive(&mut app, state(Some(plan(1_200_000_000, None, 3)), true));
    let lines = draw(&mut app)?;
    assert!(shows(&lines, "3 not found in the library"), "{lines:#?}");

    let _ = arrive(&mut app, state(Some(plan(1_200_000_000, None, 0)), true));
    let lines = draw(&mut app)?;
    assert!(!shows(&lines, "not found in the library"), "{lines:#?}");
    Ok(())
}

#[test]
fn with_no_destination_chosen_the_form_asks_for_one_and_does_not_spin() -> Test {
    let empty = State {
        destinations_form: Some(DestinationsForm {
            playlists: Vec::new().into(),
            folders: Vec::new().into(),
            plan: None,
        }),
        ..State::default()
    };
    let mut app = app_with(120, 50, State::default());
    let _ = press(&mut app, KeyCode::Left);
    let _ = press(&mut app, KeyCode::Enter);
    let _ = arrive(&mut app, empty);
    let lines = draw(&mut app)?;
    assert!(shows(&lines, "Choose a destination"), "{lines:#?}");
    assert!(!shows(&lines, "Working out"), "{lines:#?}");
    assert_eq!(sdl::wake::next_wake(&app), None);
    Ok(())
}

#[test]
fn the_plan_says_how_many_songs_go_without_a_genre() -> Test {
    let mut app = app_with(120, 50, state(None, false));
    let _ = press(&mut app, KeyCode::Left);
    let _ = press(&mut app, KeyCode::Enter);
    let mut planned = state(Some(plan(1_200_000_000, None, 0)), true);
    planned.destinations.waiting_for_genre = 240;
    let _ = arrive(&mut app, planned);
    // The summary wraps, so it is read across its rows.
    let lines = draw(&mut app)?;
    assert!(shows(&lines, "240 songs have no genre yet"), "{lines:#?}");
    assert!(shows(&lines, "without one"), "{lines:#?}");
    Ok(())
}
