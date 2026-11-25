use std::path::PathBuf;
use std::time::Instant;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use sdl::app::{App, Cmd, Msg};
use sdl_core::{
    Command, Destination, DestinationLine, DestinationsCard, Device, State, Tool, ToolsStatus,
};

use crate::Test;
use crate::support::{app_with, draw, press, shows};

fn quit() -> Vec<Cmd> {
    vec![Cmd::Send(Command::Quit)]
}

fn ctrl_c(app: &mut App) -> Vec<Cmd> {
    app.update(
        Msg::Key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL)),
        Instant::now(),
    )
}

fn player() -> Device {
    Device {
        name: "SNOWSKY".to_owned(),
        mount_point: PathBuf::from("/Volumes/SNOWSKY"),
        volume_uuid: Some("U-1".to_owned()),
        free_bytes: 1,
        disk_image: false,
        not_mounted: None,
    }
}

fn state(running: bool, missing: Vec<Tool>) -> State {
    let player = player();
    State {
        players: vec![player.clone()].into(),
        tools: ToolsStatus {
            missing,
            install: None,
        },
        destinations: DestinationsCard {
            lines: vec![DestinationLine {
                destination: Destination::player(&player),
                plugged_in: true,
                format: None,
                songs_in_selection: 0,
                songs_there: 0,
                free_bytes: None,
                size_bytes: None,
                last_sync: None,
                last_scan: None,
            }]
            .into(),
            sync_out_running: running,
            ..DestinationsCard::default()
        },
        ..State::default()
    }
}

fn arrive(app: &mut App, state: State) {
    let _ = app.update(Msg::State(Box::new(state)), Instant::now());
}

#[test]
fn quitting_is_at_once_unless_a_sync_out_an_eject_or_an_install_runs() -> Test {
    // Nothing runs: `q` and Ctrl-C quit at once, even from inside a popup.
    let mut app = app_with(120, 30, state(false, Vec::new()));
    assert_eq!(press(&mut app, KeyCode::Char('q')), quit());
    assert!(app.quit);
    let mut app = app_with(120, 30, state(false, Vec::new()));
    let _ = press(&mut app, KeyCode::Char('p'));
    assert_eq!(ctrl_c(&mut app), quit());
    assert!(app.quit);

    // A sync out runs: it asks first. Enter is the safe answer; `y` quits.
    let mut app = app_with(120, 30, state(true, Vec::new()));
    assert_eq!(press(&mut app, KeyCode::Char('q')), Vec::new());
    assert!(shows(&draw(&mut app)?, "Quit?"));
    assert_eq!(press(&mut app, KeyCode::Enter), Vec::new());
    assert!(!app.quit && !shows(&draw(&mut app)?, "Quit?"));
    assert_eq!(ctrl_c(&mut app), Vec::new());
    assert_eq!(press(&mut app, KeyCode::Char('y')), quit());
    assert!(app.quit);

    // An install runs from `i` until the tools change.
    let mut app = app_with(120, 30, state(false, vec![Tool::Deno]));
    assert_eq!(
        press(&mut app, KeyCode::Char('i')),
        vec![Cmd::Send(Command::InstallTools)]
    );
    assert_eq!(press(&mut app, KeyCode::Char('q')), Vec::new());
    assert!(shows(&draw(&mut app)?, "Quit?"));
    let _ = press(&mut app, KeyCode::Char('n'));
    arrive(&mut app, state(false, Vec::new()));
    assert_eq!(press(&mut app, KeyCode::Char('q')), quit());

    // An eject runs from the answer until the player is gone.
    let mut app = app_with(120, 30, state(false, Vec::new()));
    let _ = press(&mut app, KeyCode::Right);
    let _ = press(&mut app, KeyCode::Right);
    let _ = press(&mut app, KeyCode::Char('e'));
    let _ = press(&mut app, KeyCode::Char('y'));
    assert_eq!(press(&mut app, KeyCode::Char('q')), Vec::new());
    assert!(shows(&draw(&mut app)?, "Quit?"));
    let _ = press(&mut app, KeyCode::Char('n'));
    arrive(&mut app, State::default());
    assert_eq!(press(&mut app, KeyCode::Char('q')), quit());
    Ok(())
}
