//! What runs and what waits are two signals: the border's colour says "waiting on you", a spinner
//! and a verb on the border's right say "running", and a paused stage says so.

use std::time::{Duration, Instant};

use catppuccin::PALETTE;
use ratatui::style::Color;
use sdl::app::Msg;
use sdl_core::{SourceCounts, SourcesCard, State};

use crate::Test;
use crate::support::{app_with, busy, draw, draw_coloured, is_spinner};

/// The Sources card's top border at 120 columns.
fn sources_top(lines: &[String]) -> String {
    lines[0].chars().take(44).collect()
}

#[test]
fn a_sources_card_with_held_songs_still_says_it_is_downloading() -> Test {
    // 143 held and four in hand: the border waits (yellow) and the mark says four download.
    let mut app = app_with(120, 40, busy());
    let top = sources_top(&draw(&mut app)?);
    let at = top
        .find(" 4 downloading")
        .ok_or(format!("no verb: {top}"))?;
    let spinner: String = top[..at]
        .chars()
        .last()
        .map(String::from)
        .unwrap_or_default();
    assert!(is_spinner(&spinner), "{top}");
    assert!(top.contains("⚑ 143"), "{top}");
    let buffer = draw_coloured(&mut app)?;
    let yellow: Color = PALETTE.mocha.colors.yellow.into();
    assert_eq!(buffer.cell((0, 0)).map(|cell| cell.fg), Some(yellow));
    Ok(())
}

#[test]
fn the_spinner_moves_with_time() -> Test {
    let mut app = app_with(120, 40, busy());
    let start = Instant::now();
    let _ = app.update(Msg::Wake, start);
    let before = sources_top(&draw(&mut app)?);
    let later = start
        .checked_add(Duration::from_millis(100))
        .ok_or("instant")?;
    let _ = app.update(Msg::Wake, later);
    let after = sources_top(&draw(&mut app)?);
    assert_ne!(before, after);
    Ok(())
}

fn paused(queued: u64) -> State {
    State {
        sources: SourcesCard {
            counts: SourceCounts {
                downloaded: 10,
                queued,
                ..SourceCounts::default()
            },
            downloads_paused: true,
            ..SourcesCard::default()
        },
        ..State::default()
    }
}

#[test]
fn paused_downloads_with_songs_queued_say_so_on_the_border() -> Test {
    let top = sources_top(&draw(&mut app_with(120, 40, paused(15)))?);
    assert!(top.contains("‖ paused · s resume"), "{top}");
    // Nothing queued: nothing waits on the pause.
    let top = sources_top(&draw(&mut app_with(120, 40, paused(0)))?);
    assert!(!top.contains("paused"), "{top}");
    Ok(())
}

#[test]
fn failed_songs_alone_do_not_make_the_sources_card_wait() -> Test {
    let failed = State {
        sources: SourcesCard {
            counts: SourceCounts {
                downloaded: 10,
                failed: 3,
                ..SourceCounts::default()
            },
            ..SourcesCard::default()
        },
        ..State::default()
    };
    // The chosen card's corner is heavy either way; its colour is the quiet one, not yellow.
    let quiet = draw_coloured(&mut app_with(120, 40, State::default()))?
        .cell((0, 0))
        .map(|cell| cell.fg);
    let mut app = app_with(120, 40, failed);
    let failing = draw_coloured(&mut app)?.cell((0, 0)).map(|cell| cell.fg);
    assert_eq!(quiet, failing);
    // The failed count is still there.
    let lines = draw(&mut app)?;
    assert!(lines.iter().any(|line| line.contains("✗ 3")), "{lines:#?}");
    Ok(())
}
