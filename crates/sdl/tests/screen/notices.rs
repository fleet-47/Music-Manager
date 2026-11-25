use std::path::PathBuf;
use std::time::{Duration, Instant};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use sdl::app::{App, Cmd, Msg};
use sdl_core::{Command, Device, ErrorInfo, State};

use crate::Test;
use crate::support::{app_with, draw, shows};

fn notice(message: &str, advice: &str) -> ErrorInfo {
    ErrorInfo {
        message: message.to_owned(),
        advice: advice.to_owned(),
    }
}

fn at(start: Instant, seconds: u64) -> Result<Instant, &'static str> {
    start
        .checked_add(Duration::from_secs(seconds))
        .ok_or("instant")
}

fn arrive(app: &mut App, state: State, when: Instant) -> Vec<Cmd> {
    app.update(Msg::State(Box::new(state)), when)
}

#[test]
fn the_oldest_notice_is_a_popup_that_dismisses_itself_and_pauses_the_eject_countdown() -> Test {
    let start = Instant::now();
    let rate_limit = notice(
        "Spotify asked sdl to wait 25 minutes.",
        "Start the sync again after that.",
    );
    let unknown = notice(
        "Spotify asked sdl to wait: wait unknown.",
        "Try again later.",
    );
    let mut app = app_with(120, 30, State::default());
    let both = State {
        notices: vec![rate_limit, unknown.clone()],
        ..State::default()
    };
    let _ = arrive(&mut app, both, start);
    // Only the oldest shows, with what went wrong and what to do.
    let lines = draw(&mut app)?;
    assert!(shows(&lines, "wait 25 minutes"), "{lines:#?}");
    assert!(
        shows(&lines, "Start the sync again after that."),
        "{lines:#?}"
    );
    assert!(!shows(&lines, "wait unknown"), "{lines:#?}");
    // Closing it sends dismiss for that notice, and it stays closed while the state holds it.
    let closed = app.update(
        Msg::Key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
        at(start, 1)?,
    );
    assert_eq!(closed, vec![Cmd::Send(Command::DismissNotice)]);
    assert!(!shows(&draw(&mut app)?, "wait 25 minutes"));
    // The next oldest is shown once the state moves on; a rate limit with no wait says so.
    let rest = State {
        notices: vec![unknown],
        ..State::default()
    };
    let _ = arrive(&mut app, rest, at(start, 2)?);
    assert!(shows(&draw(&mut app)?, "wait unknown"));

    // The eject countdown waits while a notice is on top, and starts again from 30 seconds when
    // the question is back on top.
    let player = Device {
        name: "SNOWSKY".to_owned(),
        mount_point: PathBuf::from("/Volumes/SNOWSKY"),
        volume_uuid: Some("U-1".to_owned()),
        free_bytes: 1,
        disk_image: false,
        not_mounted: None,
    };
    let mut app = app_with(120, 30, State::default());
    let offer = State {
        eject: Some(player.clone()),
        ..State::default()
    };
    let _ = arrive(&mut app, offer.clone(), start);
    let covered = State {
        notices: vec![notice("It went wrong.", "Try again.")],
        ..offer
    };
    let _ = arrive(&mut app, covered, at(start, 10)?);
    assert_eq!(app.update(Msg::Wake, at(start, 100)?), Vec::new());
    let _ = app.update(
        Msg::Key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)),
        at(start, 100)?,
    );
    assert!(shows(&draw(&mut app)?, "in 30 s"));
    assert_eq!(app.update(Msg::Wake, at(start, 129)?), Vec::new());
    assert_eq!(
        app.update(Msg::Wake, at(start, 130)?),
        vec![Cmd::Send(Command::Eject(player))]
    );
    Ok(())
}

#[test]
fn an_equal_notice_raised_twice_is_shown_twice() -> Test {
    let start = Instant::now();
    let same = notice(
        "Spotify asked sdl to wait: wait unknown.",
        "Try again later.",
    );
    let mut app = app_with(120, 30, State::default());
    let both = State {
        notices: vec![same.clone(), same.clone()],
        ..State::default()
    };
    let _ = arrive(&mut app, both, start);
    let closed = app.update(
        Msg::Key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
        at(start, 1)?,
    );
    assert_eq!(closed, vec![Cmd::Send(Command::DismissNotice)]);
    assert!(!shows(&draw(&mut app)?, "wait unknown"));
    // The pipeline removed the first; the second is shown.
    let rest = State {
        notices: vec![same],
        ..State::default()
    };
    let _ = arrive(&mut app, rest, at(start, 2)?);
    assert!(shows(&draw(&mut app)?, "wait unknown"));
    Ok(())
}
