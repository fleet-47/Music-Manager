use std::time::{Duration, Instant};

use ratatui::layout::Size;
use sdl::app::{App, Msg};
use sdl_core::{
    Destination, DestinationId, DestinationKind, DestinationLine, DestinationsCard, LibraryCard,
    LibraryGenres, LibraryId, SourceCounts, SourcesCard, State,
};

use crate::Test;
use crate::support::{draw, shows};

fn state(downloaded: u64, queued: u64) -> Box<State> {
    Box::new(State {
        sources: SourcesCard {
            counts: SourceCounts {
                downloaded,
                queued,
                ..SourceCounts::default()
            },
            ..SourcesCard::default()
        },
        ..State::default()
    })
}

#[test]
fn the_rate_and_time_left_come_from_the_songs_finished_in_the_last_five_minutes() -> Test {
    let start = Instant::now();
    let at = |minutes: u64| {
        start
            .checked_add(Duration::from_mins(minutes))
            .ok_or("instant")
    };
    let mut app = App::new(Size::new(120, 17), false);

    // Nothing has finished yet: neither is shown.
    let _ = app.update(Msg::State(state(100, 51)), at(0)?);
    let lines = draw(&mut app)?;
    assert!(!shows(&lines, "/min") && !shows(&lines, "◷"), "{lines:#?}");

    // 85 songs finished in the five minutes: 17 a minute; 51 still to do take 3 minutes.
    let _ = app.update(Msg::State(state(140, 51)), at(1)?);
    let _ = app.update(Msg::State(state(185, 51)), at(3)?);
    let lines = draw(&mut app)?;
    assert!(shows(&lines, "17/min"), "{lines:#?}");
    assert!(shows(&lines, "◷ 3 m"), "{lines:#?}");

    // The same songs, six minutes on, are out of the window: nothing finished lately.
    let _ = app.update(Msg::State(state(185, 51)), at(9)?);
    let lines = draw(&mut app)?;
    assert!(!shows(&lines, "/min"), "{lines:#?}");
    Ok(())
}

fn library_state(chosen: LibraryId, has: u64) -> Box<State> {
    Box::new(State {
        chosen,
        library: LibraryCard {
            genres: LibraryGenres {
                has,
                waiting: 10,
                none_found: 0,
            },
            ..LibraryCard::default()
        },
        ..State::default()
    })
}

fn destination_line(name: &str, songs_there: u64) -> DestinationLine {
    DestinationLine {
        destination: Destination {
            id: DestinationId(name.to_owned()),
            kind: DestinationKind::Folder,
            name: name.to_owned(),
        },
        plugged_in: false,
        format: None,
        songs_in_selection: 3_000,
        songs_there,
        free_bytes: None,
        size_bytes: None,
        last_sync: None,
        last_scan: None,
    }
}

fn destinations_state(there: [u64; 2]) -> Box<State> {
    Box::new(State {
        destinations: DestinationsCard {
            lines: vec![
                destination_line("First", there[0]),
                destination_line("Second", there[1]),
            ]
            .into(),
            ..DestinationsCard::default()
        },
        ..State::default()
    })
}

#[test]
fn choosing_another_library_is_not_songs_finished() -> Test {
    let start = Instant::now();
    let at = |minutes: u64| {
        start
            .checked_add(Duration::from_mins(minutes))
            .ok_or("instant")
    };
    let mut app = App::new(Size::new(120, 17), false);
    let _ = app.update(Msg::State(library_state(LibraryId::Own, 100)), at(0)?);
    let _ = app.update(
        Msg::State(library_state(LibraryId::Other("Friend".to_owned()), 2_000)),
        at(1)?,
    );
    let lines = draw(&mut app)?;
    assert!(!shows(&lines, "/min"), "{lines:#?}");
    // Songs that really finish in the new library still count.
    let _ = app.update(
        Msg::State(library_state(LibraryId::Other("Friend".to_owned()), 2_010)),
        at(2)?,
    );
    assert!(shows(&draw(&mut app)?, "2/min"));
    Ok(())
}

#[test]
fn moving_to_another_destination_line_is_not_songs_finished() -> Test {
    let start = Instant::now();
    let at = |minutes: u64| {
        start
            .checked_add(Duration::from_mins(minutes))
            .ok_or("instant")
    };
    let mut app = App::new(Size::new(120, 17), false);
    let _ = app.update(Msg::State(destinations_state([50, 1_500])), at(0)?);
    app.chosen = sdl::app::Card::Destinations;
    let _ = app.update(
        Msg::Key(crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::Down,
            crossterm::event::KeyModifiers::NONE,
        )),
        at(1)?,
    );
    let _ = app.update(Msg::State(destinations_state([50, 1_500])), at(1)?);
    let lines = draw(&mut app)?;
    assert!(!shows(&lines, "/min"), "{lines:#?}");
    Ok(())
}
