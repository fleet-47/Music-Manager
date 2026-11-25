use std::path::PathBuf;
use std::time::Instant;

use crossterm::event::KeyCode;
use sdl::app::{Cmd, Msg};
use sdl_core::{
    Command, Device, ImportChoice, ListChoice, SignInState, SourceId, SourcesForm, State,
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

    // The lists are in: Liked Songs ticked the first time, each list with its count.
    let folders = std::env::temp_dir().join(format!("sdl-sources-form-{}", std::process::id()));
    for name in ["Music", "Podcasts", ".hidden"] {
        std::fs::create_dir_all(folders.join(name))?;
    }
    let player = Device {
        name: "SNOWSKY".to_owned(),
        mount_point: PathBuf::from(&folders),
        volume_uuid: Some("U-1".to_owned()),
        free_bytes: 1,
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

    // Import from the player: its folders are offered; tick one.
    let _ = press(&mut app, KeyCode::Tab);
    let _ = press(&mut app, KeyCode::Enter);
    let _ = press(&mut app, KeyCode::Down);
    let _ = press(&mut app, KeyCode::Enter);
    let lines = draw(&mut app)?;
    assert!(
        shows(&lines, "Folders") && shows(&lines, "Music") && shows(&lines, "Podcasts"),
        "{lines:#?}"
    );
    assert!(!shows(&lines, ".hidden"), "{lines:#?}");
    let _ = press(&mut app, KeyCode::Tab);
    let _ = press(&mut app, KeyCode::Char(' '));
    // Start sends the sync with the ticks and the import choice.
    assert_eq!(
        press(&mut app, KeyCode::Enter),
        send(Command::StartSourcesSync {
            ticked: vec![SourceId(sdl_core::LIKED_SONGS_ID.to_owned())],
            import: Some(ImportChoice {
                player,
                folders: vec!["Music".to_owned()],
            }),
        })
    );
    std::fs::remove_dir_all(&folders)?;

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
