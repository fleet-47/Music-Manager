use std::path::PathBuf;
use std::time::Instant;

use crossterm::event::{KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use sdl::app::{App, Cmd, Msg};
use sdl_core::{
    Attention, AttentionKind, Command, Destination, DestinationLine, DestinationsCard, Device,
    SongList, SourceCounts, SourceId, SourceKind, SourceLine, SourcesCard, State,
};

use crate::Test;
use crate::support::{app_with, columns_of, draw, row_of, shows};

fn mouse(app: &mut App, kind: MouseEventKind, column: usize, row: usize) -> Vec<Cmd> {
    app.update(
        Msg::Mouse(MouseEvent {
            kind,
            column: u16::try_from(column).unwrap_or(0),
            row: u16::try_from(row).unwrap_or(0),
            modifiers: KeyModifiers::NONE,
        }),
        Instant::now(),
    )
}

fn click(app: &mut App, column: usize, row: usize) -> Vec<Cmd> {
    mouse(app, MouseEventKind::Down(MouseButton::Left), column, row)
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

fn player(name: &str) -> (Device, DestinationLine) {
    let device = Device {
        name: name.to_owned(),
        mount_point: PathBuf::from(format!("/Volumes/{name}")),
        volume_uuid: Some(format!("U-{name}")),
        free_bytes: 1,
        size_bytes: None,
        disk_image: false,
        not_mounted: None,
    };
    let line = DestinationLine {
        destination: Destination::player(&device),
        plugged_in: true,
        choice: sdl_core::DestinationChoice::default(),
        other_library: None,
        songs_in_selection: 0,
        songs_there: 0,
        free_bytes: None,
        size_bytes: None,
        last_sync: None,
        last_scan: None,
    };
    (device, line)
}

fn state() -> State {
    let (a, line_a) = player("Alpha");
    let (b, line_b) = player("Beta");
    State {
        players: vec![a, b].into(),
        sources: SourcesCard {
            lines: vec![source("Gym"), source("Road trip")].into(),
            ..SourcesCard::default()
        },
        destinations: DestinationsCard {
            lines: vec![line_a, line_b].into(),
            ..DestinationsCard::default()
        },
        ..State::default()
    }
}

/// Whether the keyboard is on the line of `name` below the border, in the columns from `from`.
fn marked(lines: &[String], name: &str, from: usize) -> Result<bool, String> {
    // A line's name follows its kind glyph; the headline also names a destination.
    let (row, at) = (1..lines.len())
        .find_map(|row| {
            columns_of(lines, row, name)
                .into_iter()
                .find(|at| {
                    *at >= from
                        && lines[row]
                            .chars()
                            .nth(at.saturating_sub(2))
                            .is_some_and(|c| "●○▸≣♥▶↗⇤".contains(c))
                })
                .map(|at| (row, at))
        })
        .ok_or_else(|| format!("no line for {name}: {lines:#?}"))?;
    Ok(lines[row].chars().nth(at.saturating_sub(4)) == Some('›'))
}

#[test]
fn a_click_chooses_a_card_or_line_or_presses_a_footer_key_and_the_wheel_scrolls_the_list() -> Test {
    let mut app = app_with(120, 30, state());
    // A click lands on what the last frame drew.
    let _ = draw(&mut app)?;
    // A click on a card chooses it.
    assert_eq!(click(&mut app, 60, 12), Vec::new());
    assert!(shows(&draw(&mut app)?, "› Library"));
    // A click on a line chooses that line: the second destination.
    let lines = draw(&mut app)?;
    let beta = row_of(&lines, "● Beta").ok_or("no Beta")?;
    assert_eq!(click(&mut app, 90, beta), Vec::new());
    let lines = draw(&mut app)?;
    assert!(shows(&lines, "› Destinations"), "{lines:#?}");
    assert!(
        marked(&lines, "Beta", 75)? && !marked(&lines, "Alpha", 75)?,
        "{lines:#?}"
    );
    // A click on a footer key presses it.
    let lines = draw(&mut app)?;
    let last = lines.len() - 1;
    let at = *columns_of(&lines, last, "p paste link")
        .first()
        .ok_or("no key")?;
    let _ = click(&mut app, at + 2, last);
    assert!(shows(&draw(&mut app)?, "Paste links"));
    // Closing it by its own footer key.
    let lines = draw(&mut app)?;
    let at = *columns_of(&lines, last, "Esc cancel")
        .first()
        .ok_or("no key")?;
    let _ = click(&mut app, at, last);
    assert!(!shows(&draw(&mut app)?, "Paste links"));

    // The wheel moves along the list under it: Sources has no line chosen, one turn chooses the
    // first, the next the second.
    let mut app = app_with(120, 30, state());
    let _ = draw(&mut app)?;
    let _ = mouse(&mut app, MouseEventKind::ScrollDown, 10, 10);
    assert!(marked(&draw(&mut app)?, "Gym", 0)?);
    let _ = mouse(&mut app, MouseEventKind::ScrollDown, 10, 10);
    let lines = draw(&mut app)?;
    assert!(
        marked(&lines, "Road trip", 0)? && !marked(&lines, "Gym", 0)?,
        "{lines:#?}"
    );
    let _ = mouse(&mut app, MouseEventKind::ScrollUp, 10, 10);
    assert!(marked(&draw(&mut app)?, "Gym", 0)?);

    // In a popup: a click on a button presses it, and the wheel scrolls a long list.
    let many: Vec<Attention> = (0..30)
        .map(|n| Attention {
            kind: AttentionKind::Held,
            title: format!("Song {n}"),
            artist: "Artist".to_owned(),
            reason: "No match.".to_owned(),
        })
        .collect();
    let mut app = app_with(120, 40, state());
    let _ = app.update(
        Msg::Key(crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::Char('a'),
            KeyModifiers::NONE,
        )),
        Instant::now(),
    );
    let _ = app.update(
        Msg::State(Box::new(State {
            songs_open: Some(SongList::Attention(many.into())),
            ..state()
        })),
        Instant::now(),
    );
    let lines = draw(&mut app)?;
    assert!(
        shows(&lines, "Song 0") && !shows(&lines, "Song 29"),
        "{lines:#?}"
    );
    for _ in 0..100 {
        let _ = mouse(&mut app, MouseEventKind::ScrollDown, 60, 20);
    }
    let lines = draw(&mut app)?;
    assert!(
        shows(&lines, "Song 29") && !shows(&lines, "Song 0 "),
        "{lines:#?}"
    );
    let close = row_of(&lines, "Close").ok_or("no Close")?;
    let at = *columns_of(&lines, close, "Close")
        .first()
        .ok_or("no Close column")?;
    assert_eq!(
        click(&mut app, at, close),
        vec![Cmd::Send(Command::CloseAttention)]
    );
    Ok(())
}
