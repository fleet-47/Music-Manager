use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use sdl::app::Msg;
use sdl_core::{
    Destination, DestinationId, DestinationKind, DestinationLine, DestinationsCard, SourceCounts,
    SourceId, SourceKind, SourceLine, SourcesCard, State,
};

use crate::Test;
use crate::support::{app_with, columns_of, draw, press, shows};

fn destination(name: &str, plugged_in: bool, last_sync: Option<u64>) -> DestinationLine {
    DestinationLine {
        destination: Destination {
            id: DestinationId(name.to_owned()),
            kind: DestinationKind::Player,
            name: name.to_owned(),
        },
        plugged_in,
        choice: sdl_core::DestinationChoice::default(),
        other_library: None,
        songs_in_selection: 10,
        songs_there: 0,
        free_bytes: None,
        size_bytes: None,
        last_sync,
        last_scan: None,
    }
}

fn source(name: &str) -> SourceLine {
    SourceLine {
        id: SourceId(name.to_owned()),
        kind: SourceKind::SpotifyPlaylist,
        name: name.to_owned(),
        counts: SourceCounts::default(),
        last_sync: None,
        being_listed: false,
        listed: None,
    }
}

/// Whether the keyboard is on the line of `name`: a `›` two columns before its glyph.
fn marked(lines: &[String], name: &str) -> Result<bool, String> {
    // Below the border, where marks are.
    // A line's name follows its kind glyph; the headline also names a destination.
    let (row, at) = (1..lines.len())
        .find_map(|row| {
            columns_of(lines, row, name)
                .into_iter()
                .find(|at| {
                    lines[row]
                        .chars()
                        .nth(at.saturating_sub(2))
                        .is_some_and(|c| "●○▸≣♥▶↗⇤".contains(c))
                })
                .map(|at| (row, at))
        })
        .ok_or_else(|| format!("no line for {name}: {lines:#?}"))?;
    let before: Vec<char> = lines[row].chars().take(at).collect();
    Ok(before.iter().rev().nth(3) == Some(&'›'))
}

#[test]
fn arrows_and_tab_choose_a_card_and_up_and_down_choose_a_line() -> Test {
    let state = State {
        sources: SourcesCard {
            lines: vec![source("Gym"), source("Road trip")].into(),
            ..SourcesCard::default()
        },
        destinations: DestinationsCard {
            lines: vec![
                destination("Walkman", false, Some(100)),
                destination("SNOWSKY", true, Some(50)),
                destination("Old", false, Some(200)),
            ]
            .into(),
            ..DestinationsCard::default()
        },
        ..State::default()
    };
    let mut app = app_with(120, 24, state);
    // Sources is chosen at start; no source line has the keyboard yet.
    let lines = draw(&mut app)?;
    assert!(!marked(&lines, "Gym")?);
    // Right, then Tab, walk the cards: Library, then Destinations.
    let _ = press(&mut app, KeyCode::Right);
    assert!(shows(&draw(&mut app)?, "› Library"));
    let _ = press(&mut app, KeyCode::Tab);
    assert!(shows(&draw(&mut app)?, "› Destinations"));
    // The chosen destination is the plugged-in player at start.
    assert!(marked(&draw(&mut app)?, "SNOWSKY")?);
    // Down and Up move the keyboard along the destinations.
    let _ = press(&mut app, KeyCode::Down);
    let lines = draw(&mut app)?;
    assert!(
        marked(&lines, "Old")? && !marked(&lines, "SNOWSKY")?,
        "{lines:#?}"
    );
    let _ = press(&mut app, KeyCode::Up);
    let _ = press(&mut app, KeyCode::Up);
    assert!(marked(&draw(&mut app)?, "Walkman")?);
    // Left and Shift+Tab walk back.
    let _ = press(&mut app, KeyCode::Left);
    assert!(shows(&draw(&mut app)?, "› Library"));
    let _ = app.update(
        Msg::Key(KeyEvent::new(KeyCode::BackTab, KeyModifiers::SHIFT)),
        std::time::Instant::now(),
    );
    let lines = draw(&mut app)?;
    assert!(shows(&lines, "› Sources"), "{lines:#?}");
    // On Sources, Down chooses the first line, and a second Down the next.
    let _ = press(&mut app, KeyCode::Down);
    assert!(marked(&draw(&mut app)?, "Gym")?);
    let _ = press(&mut app, KeyCode::Down);
    let lines = draw(&mut app)?;
    assert!(
        marked(&lines, "Road trip")? && !marked(&lines, "Gym")?,
        "{lines:#?}"
    );
    Ok(())
}
