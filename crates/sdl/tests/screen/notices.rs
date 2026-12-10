use std::path::PathBuf;
use std::time::{Duration, Instant};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use sdl::app::{App, Cmd, Msg};
use sdl_core::{Command, Device, ErrorInfo, Notice, State};

use crate::Test;
use crate::support::{app_with, draw, shows};

fn notice(id: u64, message: &str, advice: &str) -> Notice {
    Notice {
        id,
        kind: sdl_core::NoticeKind::Problem,
        info: ErrorInfo {
            message: message.to_owned(),
            advice: advice.to_owned(),
        },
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
        1,
        "Spotify asked sdl to wait 25 minutes.",
        "Start the sync again after that.",
    );
    let unknown = notice(
        2,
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
    assert_eq!(closed, vec![Cmd::Send(Command::DismissNotice(1))]);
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
        size_bytes: None,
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
        notices: vec![notice(1, "It went wrong.", "Try again.")],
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
        1,
        "Spotify asked sdl to wait: wait unknown.",
        "Try again later.",
    );
    let mut app = app_with(120, 30, State::default());
    let both = State {
        notices: vec![
            same.clone(),
            Notice {
                id: 2,
                ..same.clone()
            },
        ],
        ..State::default()
    };
    let _ = arrive(&mut app, both, start);
    let closed = app.update(
        Msg::Key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
        at(start, 1)?,
    );
    assert_eq!(closed, vec![Cmd::Send(Command::DismissNotice(1))]);
    // The second, equal in words, is a notice of its own and shows once the first is closed.
    assert!(shows(&draw(&mut app)?, "wait unknown"));
    assert_eq!(
        app.update(
            Msg::Key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
            at(start, 2)?,
        ),
        vec![Cmd::Send(Command::DismissNotice(2))]
    );
    assert!(!shows(&draw(&mut app)?, "wait unknown"));
    Ok(())
}

#[test]
fn closing_a_notice_hides_only_that_numbered_notice() -> Test {
    let start = Instant::now();
    let a = notice(1, "Notice A went wrong.", "Do A.");
    let b = notice(2, "Notice B went wrong.", "Do B.");
    let close = |app: &mut App, seconds: u64| -> Result<Vec<Cmd>, &'static str> {
        Ok(app.update(
            Msg::Key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
            at(start, seconds)?,
        ))
    };
    let holding = |notices: Vec<Notice>| State {
        notices,
        ..State::default()
    };

    // With [A], after closing A a state holding [B] shows B, though it holds as many notices.
    let mut app = app_with(120, 30, holding(vec![a.clone()]));
    assert_eq!(
        close(&mut app, 1)?,
        vec![Cmd::Send(Command::DismissNotice(1))]
    );
    let _ = arrive(&mut app, holding(vec![b.clone()]), at(start, 2)?);
    assert!(shows(&draw(&mut app)?, "Notice B"));

    // A state still holding [A, B] shows B once A is closed, and again when it arrives anew.
    let mut app = app_with(120, 30, holding(vec![a.clone(), b.clone()]));
    assert_eq!(
        close(&mut app, 1)?,
        vec![Cmd::Send(Command::DismissNotice(1))]
    );
    let lines = draw(&mut app)?;
    assert!(
        shows(&lines, "Notice B") && !shows(&lines, "Notice A"),
        "{lines:#?}"
    );
    let _ = arrive(&mut app, holding(vec![a.clone(), b.clone()]), at(start, 2)?);
    let lines = draw(&mut app)?;
    assert!(
        shows(&lines, "Notice B") && !shows(&lines, "Notice A"),
        "{lines:#?}"
    );
    // Closing B sends B's number.
    assert_eq!(
        close(&mut app, 3)?,
        vec![Cmd::Send(Command::DismissNotice(2))]
    );
    Ok(())
}

#[test]
fn a_notice_is_titled_by_its_kind_and_says_how_many_wait() -> Test {
    let of = |id, kind| Notice {
        kind,
        ..notice(id, "Something", "Do this.")
    };
    let state = State {
        notices: vec![
            of(1, sdl_core::NoticeKind::RateLimit),
            of(2, sdl_core::NoticeKind::Skipped),
            of(3, sdl_core::NoticeKind::Problem),
        ],
        ..State::default()
    };
    let start = Instant::now();
    let mut app = app_with(120, 30, State::default());
    let _ = arrive(&mut app, state, start);
    let lines = draw(&mut app)?;
    assert!(shows(&lines, "Spotify rate limit · 1 of 3"), "{lines:#?}");
    let close = |app: &mut App| {
        app.update(
            Msg::Key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
            start,
        )
    };
    let _ = close(&mut app);
    assert!(shows(&draw(&mut app)?, "Some entries skipped · 1 of 2"));
    let _ = close(&mut app);
    let lines = draw(&mut app)?;
    assert!(shows(&lines, "Problem"), "{lines:#?}");
    assert!(!shows(&lines, " of "), "{lines:#?}");
    Ok(())
}
