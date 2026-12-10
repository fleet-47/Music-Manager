//! What the tests share: an app of a size, a frame drawn into the `TestBackend` as lines of text,
//! and a search in them.

use std::time::Instant;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::layout::Size;
use sdl::app::{App, Cmd, Msg};
use sdl::theme::Theme;
use sdl::view;
use sdl_core::State;

/// An app of `width` by `height` showing `state`.
pub fn app_with(width: u16, height: u16, state: State) -> App {
    let mut app = App::new(Size::new(width, height), false);
    let _ = app.update(Msg::State(Box::new(state)), Instant::now());
    app
}

/// Draw `app` at its size and read the frame as one string per row.
pub fn draw(app: &mut App) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    let size = app.size;
    let mut terminal = Terminal::new(TestBackend::new(size.width, size.height))?;
    terminal.draw(|frame| {
        let _ = view::draw(frame, app, Theme::new(false));
    })?;
    let buffer = terminal.backend().buffer();
    Ok((0..size.height)
        .map(|y| {
            (0..size.width)
                .filter_map(|x| buffer.cell((x, y)).map(|cell| cell.symbol().to_owned()))
                .collect::<String>()
                // Words that must stay together are joined with no-break spaces.
                .replace('\u{a0}', " ")
        })
        .collect())
}

/// Draw `app` with colours and return the buffer, to look at styles.
pub fn draw_coloured(app: &mut App) -> Result<Buffer, Box<dyn std::error::Error>> {
    let size = app.size;
    let mut terminal = Terminal::new(TestBackend::new(size.width, size.height))?;
    terminal.draw(|frame| {
        let _ = view::draw(frame, app, Theme::new(true));
    })?;
    Ok(terminal.backend().buffer().clone())
}

/// The columns (counted in characters) where `text` starts on `row`.
pub fn columns_of(lines: &[String], row: usize, text: &str) -> Vec<usize> {
    let Some(line) = lines.get(row) else {
        return Vec::new();
    };
    let chars: Vec<char> = line.chars().collect();
    let needle: Vec<char> = text.chars().collect();
    (0..chars.len())
        .filter(|at| chars.get(*at..at.saturating_add(needle.len())) == Some(needle.as_slice()))
        .collect()
}

/// The first row holding `text`.
pub fn row_of(lines: &[String], text: &str) -> Option<usize> {
    lines.iter().position(|line| line.contains(text))
}

/// A frame of the default state at `width` by `height`.
pub fn blank(width: u16, height: u16) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    draw(&mut app_with(width, height, State::default()))
}

/// Whether any row of the frame holds `text`.
pub fn shows(lines: &[String], text: &str) -> bool {
    lines.iter().any(|line| line.contains(text))
}

/// Press `code` and answer with the commands that come out.
pub fn press(app: &mut App, code: KeyCode) -> Vec<Cmd> {
    app.update(
        Msg::Key(KeyEvent::new(code, KeyModifiers::NONE)),
        Instant::now(),
    )
}

/// A song in hand.
pub fn song(title: &str, artist: &str) -> sdl_core::WantedSong {
    sdl_core::WantedSong {
        source: sdl_core::SongSource::Spotify {
            track_id: title.to_owned(),
        },
        title: title.to_owned(),
        artists: vec![artist.to_owned()],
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

/// A state as a live run has it: about 2,000 songs, some queued, held and failed, five sources,
/// two destinations, four songs downloading and one getting its genre, and a rate.
pub fn busy() -> State {
    use sdl_core::{
        Finished, LibraryCard, LibraryGenres, LibraryId, LibrarySummary, SourceCounts, SourceId,
        SourceKind, SourceLine, SourcesCard,
    };
    let source = |kind, name: &str, downloaded, held, failed, queued| SourceLine {
        id: SourceId(name.to_owned()),
        kind,
        name: name.to_owned(),
        counts: SourceCounts {
            downloaded,
            held,
            failed,
            queued,
        },
        last_sync: None,
        being_listed: false,
        listed: None,
    };
    let minutes: Vec<u32> = (0..30_u32)
        .map(|at| {
            at.saturating_mul(7)
                .checked_rem(13)
                .unwrap_or(0)
                .saturating_add(8)
        })
        .collect();
    State {
        chosen: LibraryId::Own,
        libraries: vec![LibrarySummary {
            id: LibraryId::Own,
            name: "Me".to_owned(),
            songs: 2_053,
            reachable: true,
        }]
        .into(),
        sources: SourcesCard {
            counts: SourceCounts {
                downloaded: 2_053,
                held: 143,
                failed: 3,
                queued: 15,
            },
            lines: vec![
                source(SourceKind::Liked, "Liked Songs", 1_900, 131, 2, 12),
                source(SourceKind::SpotifyPlaylist, "Road trip", 31, 0, 0, 0),
                source(SourceKind::LinkPlaylist, "Synthwave mix", 10, 2, 0, 2),
                source(SourceKind::SingleLinks, "Links", 2, 0, 1, 1),
                source(SourceKind::Player, "SNOWSKY", 110, 10, 0, 0),
            ]
            .into(),
            in_hand: vec![
                song("Judy Is a Punk", "Ramones"),
                song("Heart of Glass", "Blondie"),
                song("Once in a Lifetime", "Talking Heads"),
                song("Marquee Moon", "Television"),
            ],
            downloads_paused: false,
            finished: Finished {
                per_minute: minutes.clone().into(),
            },
        },
        library: LibraryCard {
            genres: LibraryGenres {
                has: 1_802,
                waiting: 240,
                none_found: 11,
            },
            in_hand: Some(song("Psycho Killer", "Talking Heads")),
            finished: Finished {
                per_minute: minutes.into(),
            },
            reading: false,
        },
        destinations: busy_destinations(),
        ..State::default()
    }
}

/// The two destinations of [`busy`]: a plugged-in player and a folder.
fn busy_destinations() -> sdl_core::DestinationsCard {
    use sdl_core::{Destination, DestinationId, DestinationKind, DestinationLine, Finished};
    let destination = |kind, name: &str, plugged_in, there| DestinationLine {
        destination: Destination {
            id: DestinationId(name.to_owned()),
            kind,
            name: name.to_owned(),
        },
        plugged_in,
        choice: sdl_core::DestinationChoice::default(),
        other_library: None,
        songs_in_selection: 2_053,
        songs_there: there,
        free_bytes: Some(22_800_000_000),
        size_bytes: Some(64_000_000_000),
        last_sync: None,
        last_scan: None,
    };
    sdl_core::DestinationsCard {
        lines: vec![
            destination(DestinationKind::Player, "SNOWSKY", true, 1_792),
            destination(DestinationKind::Folder, "Music-converted", false, 2_053),
        ]
        .into(),
        waiting_for_genre: 240,
        sync_out_running: false,
        sync_out: None,
        finished: Finished::default(),
    }
}

/// Whether `text` is one frame of the spinner (braille).
pub fn is_spinner(text: &str) -> bool {
    !text.is_empty() && text.chars().all(|c| ('\u{2800}'..='\u{28ff}').contains(&c))
}
