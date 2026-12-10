use std::path::PathBuf;
use std::time::Instant;

use crossterm::event::KeyCode;
use sdl::app::{Cmd, Msg};
use sdl_core::{
    Command, Device, ImportChoice, ListChoice, SignInState, SourceCounts, SourceId, SourceKind,
    SourceLine, SourcesCard, SourcesForm, State,
};

use crate::Test;
use crate::support::{app_with, draw, press, shows};

fn send(command: Command) -> Vec<Cmd> {
    vec![Cmd::Send(command)]
}

fn form(sign_in: SignInState, lists: Vec<ListChoice>, players: Vec<Device>) -> State {
    State {
        sources_form: Some(SourcesForm {
            sign_in,
            lists: lists.into(),
            folders: Vec::new().into(),
        }),
        players: players.into(),
        ..State::default()
    }
}

fn list(name: &str, id: &str, count: usize) -> ListChoice {
    ListChoice {
        name: name.to_owned(),
        id: id.to_owned(),
        count,
    }
}

fn arrive(app: &mut sdl::app::App, state: State) {
    let _ = app.update(Msg::State(Box::new(state)), Instant::now());
}

#[test]
fn the_sources_form_follows_the_sign_in_then_ticks_lists_and_imports_from_a_player() -> Test {
    let mut app = app_with(120, 40, State::default());
    // Enter on Sources asks the pipeline for the form.
    assert_eq!(press(&mut app, KeyCode::Enter), send(Command::OpenSources));

    // The browser is needed: Continue or Cancel.
    arrive(
        &mut app,
        form(SignInState::NeedsBrowser, Vec::new(), Vec::new()),
    );
    let lines = draw(&mut app)?;
    assert!(
        shows(&lines, "Sync opens your browser to sign in"),
        "{lines:#?}"
    );
    assert!(
        shows(&lines, "Continue") && shows(&lines, "Cancel"),
        "{lines:#?}"
    );
    assert_eq!(
        press(&mut app, KeyCode::Enter),
        send(Command::ContinueSignIn)
    );
    assert_eq!(press(&mut app, KeyCode::Esc), send(Command::CancelSignIn));

    // The lists are in: Liked Songs ticked the first time, each list with its count. The
    // player's mount point is not on this disk: the screen reads none.
    let player = Device {
        name: "SNOWSKY".to_owned(),
        mount_point: PathBuf::from("/nowhere/SNOWSKY"),
        volume_uuid: Some("U-1".to_owned()),
        free_bytes: 1,
        size_bytes: None,
        disk_image: false,
        not_mounted: None,
    };
    let lists = vec![
        list("Liked Songs", sdl_core::LIKED_SONGS_ID, 2_117),
        list("Gym", "gym", 48),
        list("Synthwave mix", "link-1", 14),
    ];
    let mut app = app_with(120, 40, State::default());
    let _ = press(&mut app, KeyCode::Enter);
    arrive(
        &mut app,
        form(SignInState::SignedIn, lists, vec![player.clone()]),
    );
    let lines = draw(&mut app)?;
    for text in [
        "Liked Songs",
        "2,117 songs",
        "Gym",
        "Synthwave mix",
        "Import from",
        "1 of 3 ticked",
    ] {
        assert!(shows(&lines, text), "{text}: {lines:#?}");
    }
    assert!(!shows(&lines, "Folders"), "{lines:#?}");

    // Choosing a player under Import from sends the command naming it.
    let _ = press(&mut app, KeyCode::Tab);
    let _ = press(&mut app, KeyCode::Enter);
    let _ = press(&mut app, KeyCode::Down);
    assert_eq!(
        press(&mut app, KeyCode::Enter),
        send(Command::ChooseImportPlayer(Some(player.clone())))
    );
    // Its folders come back in the state; tick one.
    let mut with_folders = form(
        SignInState::SignedIn,
        vec![
            list("Liked Songs", sdl_core::LIKED_SONGS_ID, 2_117),
            list("Gym", "gym", 48),
        ],
        vec![player.clone()],
    );
    if let Some(shown) = with_folders.sources_form.as_mut() {
        shown.folders = vec!["Music".to_owned(), "Podcasts".to_owned()].into();
    }
    arrive(&mut app, with_folders);
    let lines = draw(&mut app)?;
    assert!(
        shows(&lines, "Folders") && shows(&lines, "Music") && shows(&lines, "Podcasts"),
        "{lines:#?}"
    );
    let _ = press(&mut app, KeyCode::Tab);
    let _ = press(&mut app, KeyCode::Char(' '));
    // Start sends the sync with the ticks and the import choice.
    assert_eq!(
        press(&mut app, KeyCode::Enter),
        send(Command::StartSourcesSync {
            ticked: vec![SourceId(sdl_core::LIKED_SONGS_ID.to_owned())],
            import: Some(ImportChoice {
                player: player.clone(),
                folders: vec!["Music".to_owned()],
            }),
        })
    );

    // Closing the form sends close.
    let mut app = app_with(120, 40, State::default());
    let _ = press(&mut app, KeyCode::Enter);
    arrive(
        &mut app,
        form(
            SignInState::SignedIn,
            vec![list("Gym", "gym", 48)],
            Vec::new(),
        ),
    );
    assert_eq!(press(&mut app, KeyCode::Esc), send(Command::CloseSources));
    Ok(())
}

#[test]
fn the_sources_form_shows_a_busy_line_while_the_stored_sign_in_is_tried_and_while_lists_are_fetched()
-> Test {
    let mut app = app_with(120, 40, State::default());
    let _ = press(&mut app, KeyCode::Enter);
    arrive(
        &mut app,
        form(SignInState::Checking, Vec::new(), Vec::new()),
    );
    let lines = draw(&mut app)?;
    assert!(shows(&lines, "Checking your sign-in"), "{lines:#?}");

    arrive(
        &mut app,
        form(SignInState::SignedIn, Vec::new(), Vec::new()),
    );
    let lines = draw(&mut app)?;
    assert!(shows(&lines, "Reading your lists"), "{lines:#?}");
    Ok(())
}

fn ticked_line(id: &str, kind: SourceKind) -> SourceLine {
    SourceLine {
        id: SourceId(id.to_owned()),
        kind,
        name: id.to_owned(),
        counts: SourceCounts::default(),
        last_sync: None,
        being_listed: false,
        listed: None,
    }
}

#[test]
fn the_tick_list_offers_and_sends_only_listed_sources() -> Test {
    // The card has a line for the Links source and for a player imported from, besides the lists.
    let mut state = form(
        SignInState::SignedIn,
        vec![
            list("Liked Songs", sdl_core::LIKED_SONGS_ID, 2_117),
            list("Gym", "gym", 48),
            list("Rest", "rest", 9),
        ],
        Vec::new(),
    );
    state.sources = SourcesCard {
        lines: vec![
            ticked_line(sdl_core::LIKED_SONGS_ID, SourceKind::Liked),
            ticked_line("gym", SourceKind::SpotifyPlaylist),
            ticked_line("links", SourceKind::SingleLinks),
            ticked_line("U-1", SourceKind::Player),
        ]
        .into(),
        ..SourcesCard::default()
    };
    let mut app = app_with(120, 40, State::default());
    let _ = press(&mut app, KeyCode::Enter);
    arrive(&mut app, state);
    let lines = draw(&mut app)?;
    assert!(shows(&lines, "2 of 3 ticked"), "{lines:#?}");
    // Start sends Liked Songs and Gym only, in whatever order the form keeps them.
    let mut sent = press(&mut app, KeyCode::Enter);
    if let Some(Cmd::Send(Command::StartSourcesSync { ticked, .. })) = sent.first_mut() {
        ticked.sort_by(|a, b| a.0.cmp(&b.0));
    }
    assert_eq!(
        sent,
        send(Command::StartSourcesSync {
            ticked: vec![
                SourceId("gym".to_owned()),
                SourceId(sdl_core::LIKED_SONGS_ID.to_owned()),
            ],
            import: None,
        })
    );
    Ok(())
}

#[test]
fn choosing_none_under_import_from_sends_the_command_with_none() -> Test {
    let player = Device {
        name: "SNOWSKY".to_owned(),
        mount_point: PathBuf::from("/nowhere/SNOWSKY"),
        volume_uuid: Some("U-1".to_owned()),
        free_bytes: 1,
        size_bytes: None,
        disk_image: false,
        not_mounted: None,
    };
    let mut app = app_with(120, 40, State::default());
    let _ = press(&mut app, KeyCode::Enter);
    arrive(
        &mut app,
        form(
            SignInState::SignedIn,
            vec![list("Gym", "gym", 48)],
            vec![player],
        ),
    );
    let _ = press(&mut app, KeyCode::Tab);
    let _ = press(&mut app, KeyCode::Enter);
    let _ = press(&mut app, KeyCode::Down);
    let _ = press(&mut app, KeyCode::Enter);
    let _ = press(&mut app, KeyCode::Enter);
    let _ = press(&mut app, KeyCode::Up);
    assert_eq!(
        press(&mut app, KeyCode::Enter),
        send(Command::ChooseImportPlayer(None))
    );
    // With none chosen there is no Folders field.
    assert!(!shows(&draw(&mut app)?, "Folders"));
    Ok(())
}
