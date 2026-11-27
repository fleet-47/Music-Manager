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
        size_bytes: None,
        disk_image: false,
        not_mounted: None,
    }
}

/// What runs, as the state says: a sync out, an eject, a tools install.
#[derive(Clone, Copy, Default)]
struct Running {
    sync_out: bool,
    eject: bool,
    install: bool,
}

fn state(running: Running, missing: Vec<Tool>) -> State {
    let player = player();
    State {
        players: vec![player.clone()].into(),
        tools: ToolsStatus {
            missing,
            install: None,
            installing: running.install,
        },
        destinations: DestinationsCard {
            lines: vec![DestinationLine {
                destination: Destination::player(&player),
                plugged_in: true,
                choice: sdl_core::DestinationChoice::default(),
                other_library: None,
                songs_in_selection: 0,
                songs_there: 0,
                free_bytes: None,
                size_bytes: None,
                last_sync: None,
                last_scan: None,
            }]
            .into(),
            sync_out_running: running.sync_out,
            ..DestinationsCard::default()
        },
        ejecting: running.eject,
        ..State::default()
    }
}

fn arrive(app: &mut App, state: State) {
    let _ = app.update(Msg::State(Box::new(state)), Instant::now());
}

#[test]
fn quitting_is_at_once_unless_the_state_says_a_sync_out_an_eject_or_an_install_runs() -> Test {
    let nothing = Running::default();
    // Nothing runs: `q` and Ctrl-C quit at once, even from inside a popup.
    let mut app = app_with(120, 30, state(nothing, Vec::new()));
    assert_eq!(press(&mut app, KeyCode::Char('q')), quit());
    assert!(app.quit);
    let mut app = app_with(120, 30, state(nothing, Vec::new()));
    let _ = press(&mut app, KeyCode::Char('p'));
    assert_eq!(ctrl_c(&mut app), quit());
    assert!(app.quit);

    // A sync out runs: it asks first. Enter is the safe answer; `y` quits.
    let sync_out = Running {
        sync_out: true,
        ..nothing
    };
    let mut app = app_with(120, 30, state(sync_out, Vec::new()));
    assert_eq!(press(&mut app, KeyCode::Char('q')), Vec::new());
    assert!(shows(&draw(&mut app)?, "Quit?"));
    assert_eq!(press(&mut app, KeyCode::Enter), Vec::new());
    assert!(!app.quit && !shows(&draw(&mut app)?, "Quit?"));
    assert_eq!(ctrl_c(&mut app), Vec::new());
    assert_eq!(press(&mut app, KeyCode::Char('y')), quit());
    assert!(app.quit);

    // An install runs while the state says so, and not because `i` was pressed.
    let mut app = app_with(120, 30, state(nothing, vec![Tool::Deno]));
    assert_eq!(
        press(&mut app, KeyCode::Char('i')),
        vec![Cmd::Send(Command::InstallTools)]
    );
    assert_eq!(press(&mut app, KeyCode::Char('q')), quit());
    let installing = Running {
        install: true,
        ..nothing
    };
    let mut app = app_with(120, 30, state(installing, vec![Tool::Deno]));
    assert_eq!(press(&mut app, KeyCode::Char('q')), Vec::new());
    assert!(shows(&draw(&mut app)?, "Quit?"));
    let _ = press(&mut app, KeyCode::Char('n'));
    arrive(&mut app, state(nothing, Vec::new()));
    assert_eq!(press(&mut app, KeyCode::Char('q')), quit());

    // An eject runs while the state says so, and not because it was answered.
    let mut app = app_with(120, 30, state(nothing, Vec::new()));
    let _ = press(&mut app, KeyCode::Right);
    let _ = press(&mut app, KeyCode::Right);
    let _ = press(&mut app, KeyCode::Char('e'));
    let _ = press(&mut app, KeyCode::Char('y'));
    assert_eq!(press(&mut app, KeyCode::Char('q')), quit());
    let ejecting = Running {
        eject: true,
        ..nothing
    };
    let mut app = app_with(120, 30, state(ejecting, Vec::new()));
    assert_eq!(press(&mut app, KeyCode::Char('q')), Vec::new());
    assert!(shows(&draw(&mut app)?, "Quit?"));
    let _ = press(&mut app, KeyCode::Char('n'));
    arrive(&mut app, state(nothing, Vec::new()));
    assert_eq!(press(&mut app, KeyCode::Char('q')), quit());
    Ok(())
}
