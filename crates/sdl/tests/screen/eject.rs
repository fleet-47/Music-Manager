use std::path::PathBuf;
use std::time::{Duration, Instant};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use sdl::app::{App, Cmd, Msg};
use sdl_core::{Command, Device, State};

use crate::Test;
use crate::support::{app_with, draw, shows};

fn snowsky() -> Device {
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

fn offered() -> State {
    State {
        eject: Some(snowsky()),
        ..State::default()
    }
}

/// `seconds` after `start`.
fn at(start: Instant, seconds: u64) -> Result<Instant, &'static str> {
    start
        .checked_add(Duration::from_secs(seconds))
        .ok_or("instant")
}

fn key(app: &mut App, code: KeyCode, when: Instant) -> Vec<Cmd> {
    app.update(Msg::Key(KeyEvent::new(code, KeyModifiers::NONE)), when)
}

fn eject() -> Vec<Cmd> {
    vec![Cmd::Send(Command::Eject(snowsky()))]
}

#[test]
fn the_eject_question_counts_down_from_thirty_seconds_and_answers_by_key() -> Test {
    let start = Instant::now();
    // The state holds an offer: the question shows, counting down from 30 seconds.
    let mut app = app_with(120, 30, State::default());
    assert_eq!(
        app.update(Msg::State(Box::new(offered())), start),
        Vec::new()
    );
    let lines = draw(&mut app)?;
    assert!(shows(&lines, "Eject SNOWSKY?"), "{lines:#?}");
    assert!(shows(&lines, "in 30 s"), "{lines:#?}");
    let _ = app.update(Msg::Wake, at(start, 10)?);
    assert!(shows(&draw(&mut app)?, "in 20 s"));
    // At zero it ejects by itself, and the question goes.
    assert_eq!(app.update(Msg::Wake, at(start, 30)?), eject());
    assert!(!shows(&draw(&mut app)?, "Eject SNOWSKY?"));
    // The offer is still in the state until the pipeline answers: it does not come back.
    assert_eq!(
        app.update(Msg::State(Box::new(offered())), at(start, 31)?),
        Vec::new()
    );
    assert!(!shows(&draw(&mut app)?, "Eject SNOWSKY?"));

    // Eject answers at once.
    let mut app = app_with(120, 30, State::default());
    let _ = app.update(Msg::State(Box::new(offered())), start);
    assert_eq!(key(&mut app, KeyCode::Char('y'), at(start, 1)?), eject());
    // Keep mounted sends keep-mounted, and so does Enter, which is on it to begin with.
    let mut app = app_with(120, 30, State::default());
    let _ = app.update(Msg::State(Box::new(offered())), start);
    assert_eq!(
        key(&mut app, KeyCode::Enter, at(start, 1)?),
        vec![Cmd::Send(Command::KeepMounted)]
    );
    // Moving the focus makes Enter press Eject.
    let mut app = app_with(120, 30, State::default());
    let _ = app.update(Msg::State(Box::new(offered())), start);
    let _ = key(&mut app, KeyCode::Tab, at(start, 1)?);
    assert_eq!(key(&mut app, KeyCode::Enter, at(start, 2)?), eject());

    // The offer going away takes the question with it.
    let mut app = app_with(120, 30, State::default());
    let _ = app.update(Msg::State(Box::new(offered())), start);
    let _ = app.update(Msg::State(Box::default()), at(start, 2)?);
    assert!(!shows(&draw(&mut app)?, "Eject SNOWSKY?"));
    Ok(())
}
