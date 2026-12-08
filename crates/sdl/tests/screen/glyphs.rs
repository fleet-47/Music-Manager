use crossterm::event::KeyCode;
use ratatui::text::Span;
use sdl::app::Msg;
use sdl_core::{Attention, AttentionKind, SongList, State};

use crate::Test;
use crate::support::{app_with, busy, draw, press, row_of, shows};

/// The part of a row that is the Sources card at 160 columns.
fn sources(row: &str) -> String {
    row.chars().take(60).collect()
}

/// The part of a row that is the Destinations card at 160 columns.
fn destinations(row: &str) -> String {
    row.chars().skip(98).collect()
}

#[test]
fn a_waiting_song_has_the_hourglass_and_a_finished_one_the_tick_on_every_card() -> Test {
    let lines = draw(&mut app_with(160, 45, busy()))?;
    // Sources: queued is the hourglass.
    assert!(shows(&lines, "⧗ 15 queued"), "{lines:#?}");
    // Library: has its genre is the tick, waiting the hourglass, none found the empty set.
    let library: Vec<String> = lines
        .iter()
        .map(|row| row.chars().skip(61).take(37).collect())
        .collect();
    assert!(shows(&library, "✓ 1,802  ⧗ 240  ∅ 11"), "{library:#?}");
    // Destinations: to copy is the hourglass, on the card and on the destination's line; the
    // border says how many songs wait for a genre with the hourglass and the word.
    let destinations: Vec<String> = lines.iter().map(|row| destinations(row)).collect();
    assert!(shows(&destinations, "✓ 1,792  ⧗ 261"), "{destinations:#?}");
    let snowsky = row_of(&destinations, "● SNOWSKY As is").ok_or("no SNOWSKY line")?;
    assert!(destinations[snowsky].contains("⧗ 261"), "{destinations:#?}");
    assert!(
        destinations[0].contains("⧗ 240 genres"),
        "{destinations:#?}"
    );
    // Single links are the link arrow.
    let single = row_of(&lines, "Links").ok_or("no Links line")?;
    assert!(sources(&lines[single]).contains("↗ Links"), "{lines:#?}");
    // The old glyphs are gone (no player is away here, so no `○` at all).
    for old in ['○', '✦', '✧', '⊘', '⎘'] {
        assert!(
            !lines.iter().any(|row| row.contains(old)),
            "{old}: {lines:#?}"
        );
    }
    Ok(())
}

#[test]
fn the_attention_list_marks_held_and_failed_songs_with_their_glyphs() -> Test {
    let mut app = app_with(120, 40, State::default());
    let _ = press(&mut app, KeyCode::Char('a'));
    let songs = vec![
        Attention {
            kind: AttentionKind::Held,
            title: "Judy Is a Punk".to_owned(),
            artist: "Ramones".to_owned(),
            reason: "No YouTube Music match was close enough.".to_owned(),
        },
        Attention {
            kind: AttentionKind::Failed,
            title: "Tadow".to_owned(),
            artist: String::new(),
            reason: "The download failed.".to_owned(),
        },
    ];
    let _ = app.update(
        Msg::State(Box::new(State {
            songs_open: Some(SongList::Attention(songs.into())),
            ..State::default()
        })),
        std::time::Instant::now(),
    );
    let lines = draw(&mut app)?;
    assert!(shows(&lines, "⚑ Judy Is a Punk · Ramones"), "{lines:#?}");
    assert!(shows(&lines, "✗ Tadow"), "{lines:#?}");
    Ok(())
}

#[test]
fn every_state_and_kind_glyph_is_one_cell_wide() {
    let glyphs = [
        sdl::glyph::DONE,
        sdl::glyph::HELD,
        sdl::glyph::FAILED,
        sdl::glyph::WAITING,
        sdl::glyph::NONE_FOUND,
        sdl::glyph::PLUGGED_IN,
        sdl::glyph::AWAY,
        sdl::glyph::FOLDER,
    ];
    let kinds = [
        sdl_core::SourceKind::Liked,
        sdl_core::SourceKind::SpotifyPlaylist,
        sdl_core::SourceKind::LinkPlaylist,
        sdl_core::SourceKind::SingleLinks,
        sdl_core::SourceKind::Player,
    ]
    .map(sdl::glyph::source);
    for glyph in glyphs.into_iter().chain(kinds) {
        assert_eq!(Span::raw(glyph).width(), 1, "{glyph}");
        assert_eq!(glyph.chars().count(), 1, "{glyph}");
    }
}
