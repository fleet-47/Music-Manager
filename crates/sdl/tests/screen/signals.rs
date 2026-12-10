//! The smaller signals of the home screen: a stage that ends, an eject running, a library folder
//! that is missing, a card drawn as one line, zero counts, the graph's caption and when each
//! source was last synced.

use std::time::Instant;

use catppuccin::PALETTE;
use ratatui::style::Color;
use sdl::app::{Card, Msg};
use sdl_core::{
    LibraryCard, LibraryGenres, LibraryId, LibrarySummary, SourceCounts, SourceId, SourceKind,
    SourceLine, SourcesCard, State,
};

use crate::Test;
use crate::support::{app_with, busy, draw, draw_coloured, row_of, shows, song};

#[test]
fn a_stage_that_stops_running_is_noted_once_for_its_card_to_flash() {
    let mut app = app_with(120, 40, busy());
    assert_eq!(app.take_ended(), Vec::<Card>::new());
    let mut idle = busy();
    idle.sources.in_hand = Vec::new();
    let _ = app.update(Msg::State(Box::new(idle.clone())), Instant::now());
    assert_eq!(app.take_ended(), vec![Card::Sources]);
    let _ = app.update(Msg::State(Box::new(idle)), Instant::now());
    assert_eq!(app.take_ended(), Vec::<Card>::new());
}

#[test]
fn an_eject_that_runs_is_on_the_destinations_border() -> Test {
    let mut state = busy();
    state.ejecting = true;
    let mut app = app_with(120, 40, state);
    app.ejecting = Some("SNOWSKY".to_owned());
    let top = draw(&mut app)?[0].clone();
    assert!(top.contains("⏏ ejecting SNOWSKY…"), "{top}");
    Ok(())
}

fn missing_library() -> State {
    let mut state = busy();
    state.libraries = vec![LibrarySummary {
        id: LibraryId::Own,
        name: "Me".to_owned(),
        songs: 2_053,
        reachable: false,
    }]
    .into();
    state.sources.in_hand = Vec::new();
    state
}

#[test]
fn a_missing_library_folder_shows_on_the_library_card_and_where_downloads_wait() -> Test {
    let mut app = app_with(160, 45, missing_library());
    let lines = draw(&mut app)?;
    assert!(lines[0].contains("⚠ folder not found"), "{}", lines[0]);
    assert!(
        shows(&lines, "Downloads wait: the folder of Me was not found"),
        "{lines:#?}"
    );
    // The Library card waits: yellow.
    let buffer = draw_coloured(&mut app)?;
    let library = (0..160_u16)
        .find(|x| {
            buffer
                .cell((*x, 0))
                .is_some_and(|cell| cell.symbol() == "╔")
        })
        .ok_or("no waiting corner")?;
    let yellow: Color = PALETTE.mocha.colors.yellow.into();
    assert_eq!(buffer.cell((library, 0)).map(|cell| cell.fg), Some(yellow));
    Ok(())
}

#[test]
fn a_card_drawn_as_one_line_marks_the_chosen_one_and_never_cuts_its_name() -> Test {
    let mut app = app_with(80, 12, busy());
    app.chosen = Card::Library;
    let lines = draw(&mut app)?;
    let library = row_of(&lines, "Library · Me ▾").ok_or(format!("{lines:#?}"))?;
    assert!(lines[library].starts_with("› Library · Me ▾"), "{lines:#?}");
    assert!(lines[library].contains("1,802/2,053"), "{lines:#?}");
    let sources = row_of(&lines, "Sources").ok_or(format!("{lines:#?}"))?;
    assert!(!lines[sources].contains('›'), "{lines:#?}");
    Ok(())
}

#[test]
fn a_state_with_no_songs_is_dim_and_keeps_its_place() -> Test {
    let state = State {
        sources: SourcesCard {
            counts: SourceCounts {
                downloaded: 10,
                failed: 0,
                held: 0,
                queued: 2,
            },
            ..SourcesCard::default()
        },
        ..State::default()
    };
    let mut app = app_with(80, 24, state);
    let lines = draw(&mut app)?;
    let row = row_of(&lines, "✓ 10").ok_or(format!("{lines:#?}"))?;
    assert!(lines[row].contains("⚑ 0"), "{lines:#?}");
    let buffer = draw_coloured(&mut app)?;
    let at = |text: &str| -> Result<u16, String> {
        let column = lines[row]
            .chars()
            .collect::<Vec<_>>()
            .windows(text.chars().count())
            .position(|window| window.iter().collect::<String>() == text)
            .ok_or(format!("no {text}"))?;
        u16::try_from(column).map_err(|error| error.to_string())
    };
    let y = u16::try_from(row)?;
    let held = buffer.cell((at("⚑ 0")?, y)).map(|cell| cell.fg);
    let done = buffer.cell((at("✓ 10")?, y)).map(|cell| cell.fg);
    let dim: Color = PALETTE.mocha.colors.subtext0.into();
    assert_eq!(held, Some(dim));
    assert_ne!(done, Some(dim));
    Ok(())
}

#[test]
fn a_tall_rate_graph_says_its_peak_and_the_minutes_it_covers() -> Test {
    let lines = draw(&mut app_with(160, 45, busy()))?;
    assert!(shows(&lines, "peak 20/min · 30 min"), "{lines:#?}");
    Ok(())
}

#[test]
fn a_source_line_says_when_it_was_last_synced() -> Test {
    let state = State {
        sources: SourcesCard {
            lines: vec![SourceLine {
                id: SourceId("gym".to_owned()),
                kind: SourceKind::SpotifyPlaylist,
                name: "Gym".to_owned(),
                counts: SourceCounts {
                    downloaded: 4,
                    ..SourceCounts::default()
                },
                last_sync: Some(sdl::fmt::now().saturating_sub(3 * 3_600 + 60)),
                being_listed: false,
                listed: None,
            }]
            .into(),
            ..SourcesCard::default()
        },
        library: LibraryCard {
            genres: LibraryGenres {
                has: 4,
                ..LibraryGenres::default()
            },
            in_hand: Some(song("A", "B")),
            ..LibraryCard::default()
        },
        ..State::default()
    };
    let lines = draw(&mut app_with(120, 30, state))?;
    let gym = row_of(&lines, "≣ Gym").ok_or(format!("{lines:#?}"))?;
    assert!(lines[gym].contains("✓ 3 h ago"), "{lines:#?}");
    Ok(())
}

fn listing(listed: sdl_core::Listed) -> State {
    State {
        sources: SourcesCard {
            lines: vec![SourceLine {
                id: SourceId("liked".to_owned()),
                kind: SourceKind::Liked,
                name: "Liked Songs".to_owned(),
                counts: SourceCounts::default(),
                last_sync: None,
                being_listed: true,
                listed: Some(listed),
            }]
            .into(),
            ..SourcesCard::default()
        },
        ..State::default()
    }
}

#[test]
fn a_listing_says_how_far_it_has_got() -> Test {
    let lines = draw(&mut app_with(
        120,
        30,
        listing(sdl_core::Listed {
            entries: 850,
            of: Some(2_117),
        }),
    ))?;
    assert!(
        shows(&lines, "Listing Liked Songs · 850 of 2,117"),
        "{lines:#?}"
    );
    let lines = draw(&mut app_with(
        120,
        30,
        listing(sdl_core::Listed {
            entries: 12,
            of: None,
        }),
    ))?;
    assert!(
        shows(&lines, "Listing Liked Songs · 12 so far"),
        "{lines:#?}"
    );
    Ok(())
}

#[test]
fn reading_the_library_spins_on_the_library_border() -> Test {
    let mut state = busy();
    state.library.in_hand = None;
    state.library.reading = true;
    let mut app = app_with(160, 45, state);
    let top = draw(&mut app)?[0].clone();
    assert!(top.contains(" reading library"), "{top}");
    assert_eq!(
        sdl::wake::next_wake(&app),
        Some(std::time::Duration::from_millis(100))
    );
    Ok(())
}
