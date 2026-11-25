use catppuccin::PALETTE;
use ratatui::buffer::Cell;
use ratatui::style::Color;
use sdl::app::Card;
use sdl_core::{DestinationsCard, LibraryCard, SourceCounts, SourcesCard, State, WantedSong};

use crate::Test;
use crate::support::{app_with, draw_coloured};

fn mocha(pick: impl Fn(&catppuccin::FlavorColors) -> catppuccin::Color) -> Color {
    pick(&PALETTE.mocha.colors).into()
}

fn song() -> WantedSong {
    WantedSong {
        source: sdl_core::SongSource::Spotify {
            track_id: "t".to_owned(),
        },
        title: "T".to_owned(),
        artists: Vec::new(),
        album: None,
        album_artist: None,
        track_number: None,
        disc_number: None,
        date: None,
        isrc: None,
        duration: None,
        cover_url: None,
    }
}

#[test]
fn the_border_tells_the_state_of_the_card() -> Test {
    // Songs are held: Sources waits for the owner. Library is the chosen card.
    let held = State {
        sources: SourcesCard {
            counts: SourceCounts {
                held: 1,
                ..SourceCounts::default()
            },
            ..SourcesCard::default()
        },
        ..State::default()
    };
    let mut app = app_with(120, 17, held);
    app.chosen = Card::Library;
    let buffer = draw_coloured(&mut app)?;
    let corner = |x: u16| -> Result<&Cell, String> {
        buffer
            .cell((x, 0))
            .ok_or_else(|| "off the screen".to_owned())
    };
    // Not chosen and waiting: double and yellow.
    let sources = corner(0)?;
    assert_eq!(sources.symbol(), "╔");
    assert_eq!(sources.fg, mocha(|c| c.yellow));
    // Chosen: heavy, lavender, filled with surface0, and the chosen mark before its name.
    let library = corner(47)?;
    assert_eq!(library.symbol(), "┏");
    assert_eq!(library.fg, mocha(|c| c.lavender));
    assert_eq!(
        buffer.cell((48, 5)).map(|cell| cell.bg),
        Some(mocha(|c| c.surface0))
    );
    let title: String = (47..60)
        .filter_map(|x| buffer.cell((x, 0)).map(|cell| cell.symbol().to_owned()))
        .collect();
    assert!(title.contains("› Library"), "{title}");
    // Neither: plain and surface2.
    let destinations = corner(75)?;
    assert_eq!(destinations.symbol(), "┌");
    assert_eq!(destinations.fg, mocha(|c| c.surface2));

    // A card whose stage runs is blue: the genre stage on Library, a sync out on Destinations.
    let running = State {
        library: LibraryCard {
            in_hand: Some(song()),
            ..LibraryCard::default()
        },
        destinations: DestinationsCard {
            sync_out_running: true,
            ..DestinationsCard::default()
        },
        ..State::default()
    };
    let mut app = app_with(120, 17, running);
    app.chosen = Card::Library;
    let buffer = draw_coloured(&mut app)?;
    let blue = mocha(|c| c.blue);
    assert_eq!(buffer.cell((47, 0)).map(|cell| cell.fg), Some(blue));
    assert_eq!(
        buffer.cell((47, 0)).map(ratatui::buffer::Cell::symbol),
        Some("┏")
    );
    assert_eq!(buffer.cell((75, 0)).map(|cell| cell.fg), Some(blue));
    Ok(())
}
