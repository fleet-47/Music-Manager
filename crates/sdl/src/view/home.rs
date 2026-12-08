//! The home screen: the three stage cards and what lies between them.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::Style;
use ratatui::widgets::Paragraph;

use super::bar;
use super::card::{self, CardSpec, Count, LineSpec};
use ratatui::text::{Line, Span};
use sdl_core::{DestinationKind, DestinationLine, Finished, Format, WantedSong};

use crate::app::{App, Card, Hits, MainTarget};
use crate::glyph;
use crate::rate;
use crate::theme::Theme;

/// The mark between two stages when the cards sit side by side.
const FROM_TO: &str = "━▶";

/// The mark between two stages when the cards are stacked.
const DOWN: &str = "▼";

/// The cards, in order.
const CARDS: [Card; 3] = [Card::Sources, Card::Library, Card::Destinations];

/// Cells of a player's storage meter.
const METER_CELLS: usize = 12;

/// The cards' rectangles, in order, side by side with two columns between them for the mark.
fn side_by_side(area: Rect) -> ([Rect; 3], [Rect; 2]) {
    let [sources, first, library, second, destinations] = Layout::horizontal([
        Constraint::Fill(5),
        Constraint::Length(2),
        Constraint::Fill(3),
        Constraint::Length(2),
        Constraint::Fill(5),
    ])
    .areas(area);
    ([sources, library, destinations], [first, second])
}

/// What `card` shows, from the state.
fn spec(app: &App, card: Card, width: u16, theme: Theme) -> CardSpec {
    match card {
        Card::Sources => sources_spec(app, width, theme),
        Card::Library => library_spec(app, width, theme),
        Card::Destinations => destinations_spec(app, width, theme),
    }
}

/// One state of a card: its glyph, number, word and colour.
const fn count(glyph: &'static str, songs: u64, word: &'static str, style: Style) -> Count {
    Count {
        glyph,
        songs,
        word,
        style,
    }
}

/// The Sources card: the songs the ticked sources name, by state, and a line for each source.
fn sources_spec(app: &App, width: u16, theme: Theme) -> CardSpec {
    let sources = &app.state.sources;
    let counts = sources.counts;
    CardSpec {
        name: "Sources".to_owned(),
        waits: counts.held > 0 || counts.failed > 0,
        runs: !sources.in_hand.is_empty() || sources.lines.iter().any(|line| line.being_listed),
        total: sources.total(),
        bar: vec![
            (counts.downloaded, theme.done()),
            (counts.held, theme.attention()),
            (counts.failed, theme.failed()),
        ],
        bar_total: sources.total(),
        counts: vec![
            count(glyph::DONE, counts.downloaded, "downloaded", theme.done()),
            count(glyph::HELD, counts.held, "held", theme.attention()),
            count(glyph::FAILED, counts.failed, "failed", theme.failed()),
            count(glyph::WAITING, counts.queued, "queued", theme.secondary()),
        ],
        mark: (counts.held > 0).then(|| {
            Line::styled(
                format!("{} {}", glyph::HELD, card::num(counts.held)),
                theme.attention(),
            )
        }),
        rate: rate_text(&app.state.sources.finished, counts.queued),
        graph: graph_of(&app.state.sources.finished, width),
        hand: sources_hand(app, theme),
        lines: source_lines(app, theme),
        keys: vec![
            (
                "s",
                if sources.downloads_paused {
                    "resume"
                } else {
                    "pause"
                },
            ),
            ("p", "paste link"),
            ("r", "review"),
            ("⏎", "sources"),
        ],
    }
}

/// The Library card: the chosen library's songs by genre state.
fn library_spec(app: &App, width: u16, theme: Theme) -> CardSpec {
    let library = &app.state.library;
    let genres = library.genres;
    let name = app
        .state
        .libraries
        .iter()
        .find(|each| each.id == app.state.chosen)
        .map_or_else(
            || "Library ▾".to_owned(),
            |chosen| format!("Library · {} ▾", chosen.name),
        );
    CardSpec {
        name,
        waits: false,
        runs: library.in_hand.is_some(),
        total: library.total(),
        bar: vec![
            (genres.has, theme.done()),
            (genres.waiting, theme.running()),
            (genres.none_found, theme.skipped()),
        ],
        bar_total: library.total(),
        counts: vec![
            count(glyph::DONE, genres.has, "has genre", theme.done()),
            count(glyph::WAITING, genres.waiting, "waiting", theme.running()),
            count(
                glyph::NONE_FOUND,
                genres.none_found,
                "none found",
                theme.skipped(),
            ),
        ],
        mark: library.in_hand.is_some().then(|| {
            Line::styled(
                format!("{} genres", sdl_form::spinner(app.spin)),
                theme.running(),
            )
        }),
        rate: rate_text(&app.state.library.finished, genres.waiting),
        graph: graph_of(&app.state.library.finished, width),
        hand: library
            .in_hand
            .iter()
            .map(|song| song_line(song, theme))
            .collect(),
        lines: Vec::new(),
        keys: vec![("l", "library"), ("g", "ask again"), ("⏎", "library")],
    }
}

/// The Destinations card: the chosen destination's numbers and a line for every destination.
fn destinations_spec(app: &App, width: u16, theme: Theme) -> CardSpec {
    let card = &app.state.destinations;
    let chosen = app.destination_index().and_then(|at| card.lines.get(at));
    let (total, present, to_copy) = chosen.map_or((0, 0, 0), |line| {
        (line.songs_in_selection, line.songs_there, line.to_copy())
    });
    let hand = chosen
        .filter(|line| line.destination.kind == DestinationKind::Player)
        .and_then(|line| meter(line, theme));
    let lines = card
        .lines
        .iter()
        .enumerate()
        .map(|(at, line)| {
            let (glyph, glyph_style) = match (line.destination.kind, line.plugged_in) {
                (DestinationKind::Folder, _) => (glyph::FOLDER, theme.secondary()),
                (DestinationKind::Player, true) => (glyph::PLUGGED_IN, theme.done()),
                (DestinationKind::Player, false) => (glyph::AWAY, theme.secondary()),
            };
            // A player that is away cannot be copied to: its line says when it was last synced.
            let reachable = line.plugged_in || line.destination.kind == DestinationKind::Folder;
            let mark = if reachable && line.to_copy() > 0 {
                Some((
                    format!("{} {}", glyph::WAITING, card::num(line.to_copy())),
                    theme.secondary(),
                ))
            } else {
                line.last_sync
                    .map(|at| (crate::fmt::day(at), theme.secondary()))
            };
            LineSpec {
                selected: app.destination_index() == Some(at),
                glyph,
                glyph_style,
                name: format!(
                    "{} {}",
                    player_label(app, line),
                    Format::device_label(line.choice.format)
                ),
                total: card::num(line.songs_there),
                parts: vec![(line.songs_there, theme.done())],
                bar_total: line.songs_in_selection,
                mark,
            }
        })
        .collect();
    CardSpec {
        name: "Destinations".to_owned(),
        waits: false,
        runs: card.sync_out_running,
        total,
        bar: vec![(present, theme.done())],
        bar_total: total,
        counts: vec![
            Count {
                glyph: glyph::DONE,
                songs: present,
                word: "there",
                style: theme.done(),
            },
            Count {
                glyph: glyph::WAITING,
                songs: to_copy,
                word: "to copy",
                style: theme.secondary(),
            },
        ],
        rate: rate_text(&app.state.destinations.finished, to_copy),
        graph: graph_of(&app.state.destinations.finished, width),
        mark: destinations_mark(app, theme),
        hand: hand.into_iter().collect(),
        lines,
        keys: vec![("s", "stop"), ("e", "eject"), ("⏎", "destinations")],
    }
}

/// `17/min ◷ 3 m` for a card's finished counts, when songs have finished lately.
fn rate_text(finished: &Finished, to_do: u64) -> Option<String> {
    rate::per_minute(finished)
        .map(|per_minute| rate::words(per_minute, rate::time_left(finished, to_do)))
}

/// Songs finished per minute over as many minutes as the card has columns.
fn graph_of(finished: &Finished, width: u16) -> Vec<u64> {
    rate::graph(finished, usize::from(width))
}

/// `♪ title · artist`.
fn song_line(song: &WantedSong, theme: Theme) -> Line<'static> {
    let artists = song.artists_joined();
    let text = if artists.is_empty() {
        format!("♪ {}", song.title)
    } else {
        format!("♪ {} · {artists}", song.title)
    };
    Line::styled(text, theme.body())
}

/// The sources being listed and the songs the download stage has in hand, one per line.
fn sources_hand(app: &App, theme: Theme) -> Vec<Line<'static>> {
    let sources = &app.state.sources;
    sources
        .lines
        .iter()
        .filter(|line| line.being_listed)
        .map(|line| Line::styled(format!("Listing {}", line.name), theme.running()))
        .chain(sources.in_hand.iter().map(|song| song_line(song, theme)))
        .collect()
}

/// The Destinations border's mark: the plugged-in player, and the songs waiting for a genre.
fn destinations_mark(app: &App, theme: Theme) -> Option<Line<'static>> {
    let card = &app.state.destinations;
    let mut spans: Vec<Span<'static>> = Vec::new();
    if let Some(player) = card
        .lines
        .iter()
        .find(|line| line.plugged_in && line.destination.kind == DestinationKind::Player)
    {
        spans.push(Span::styled(
            format!("{} {}", glyph::PLUGGED_IN, player.destination.name),
            theme.done(),
        ));
    }
    if card.waiting_for_genre > 0 {
        if !spans.is_empty() {
            spans.push(Span::raw(" "));
        }
        spans.push(Span::styled(
            format!(
                "{} {} genres",
                glyph::WAITING,
                card::num(card.waiting_for_genre)
            ),
            theme.running(),
        ));
    }
    (!spans.is_empty()).then(|| Line::from(spans))
}

/// A destination's name as the line shows it: a player listed in the state is worded from it
/// (not mounted, disk image); anything else is its stored name.
fn player_label(app: &App, line: &DestinationLine) -> String {
    app.state
        .players
        .iter()
        .find(|player| {
            line.destination.kind == DestinationKind::Player && player.id() == line.destination.id.0
        })
        .map_or_else(|| line.destination.name.clone(), sdl_core::Device::label)
}

/// A player's storage meter and free space, as far as they are known.
fn meter(line: &DestinationLine, theme: Theme) -> Option<Line<'static>> {
    let free = line.free_bytes?;
    let mut spans = Vec::new();
    if let Some(size) = line.size_bytes {
        let used = size.saturating_sub(free);
        let filled = bar::cells(&[used], size, METER_CELLS)
            .first()
            .copied()
            .unwrap_or(0);
        spans.push(Span::styled("▰".repeat(filled), theme.meter()));
        spans.push(Span::styled(
            "▱".repeat(METER_CELLS.saturating_sub(filled)),
            theme.unfilled(),
        ));
        spans.push(Span::raw(" "));
    }
    spans.push(Span::styled(
        format!("{} free", crate::fmt::bytes(free)),
        theme.secondary(),
    ));
    Some(Line::from(spans))
}

/// One line per source: its kind glyph, name, total, small bar and trailing mark.
fn source_lines(app: &App, theme: Theme) -> Vec<LineSpec> {
    app.state
        .sources
        .lines
        .iter()
        .map(|line| {
            let counts = line.counts;
            let kind = glyph::source(line.kind);
            let mark = if counts.held > 0 {
                Some((
                    format!("{} {}", glyph::HELD, card::num(counts.held)),
                    theme.attention(),
                ))
            } else if counts.total() > 0 && counts.downloaded == counts.total() {
                Some((glyph::DONE.to_owned(), theme.done()))
            } else {
                None
            };
            LineSpec {
                selected: app.source.as_ref() == Some(&line.id),
                glyph: kind,
                glyph_style: theme.secondary(),
                name: line.name.clone(),
                total: card::num(counts.total()),
                parts: vec![
                    (counts.downloaded, theme.done()),
                    (counts.held, theme.attention()),
                    (counts.failed, theme.failed()),
                ],
                bar_total: counts.total(),
                mark,
            }
        })
        .collect()
}

/// How the home screen is laid out for the room it has (F1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// Three cards side by side.
    Side,
    /// Three cards one above the other, with a mark between.
    Stacked,
    /// One line per stage: a stacked card would have too few rows.
    Lines,
}

/// Columns and rows from which the cards sit side by side.
const SIDE_COLUMNS: u16 = 100;
const SIDE_ROWS: u16 = 16;

/// Fewest rows a stacked card is given before the screen shows one line per stage.
const STACKED_ROWS: u16 = 4;

fn mode(area: Rect) -> Mode {
    if area.width >= SIDE_COLUMNS && area.height >= SIDE_ROWS {
        return Mode::Side;
    }
    // The two rows between the cards are not shared.
    let each = area.height.saturating_sub(2).saturating_div(3);
    if each < STACKED_ROWS {
        Mode::Lines
    } else {
        Mode::Stacked
    }
}

/// The cards' rectangles, one above the other, with a row between them for the mark.
fn stacked(area: Rect) -> ([Rect; 3], [Rect; 2]) {
    let [sources, first, library, second, destinations] = Layout::vertical([
        Constraint::Fill(1),
        Constraint::Length(1),
        Constraint::Fill(1),
        Constraint::Length(1),
        Constraint::Fill(1),
    ])
    .areas(area);
    ([sources, library, destinations], [first, second])
}

/// Draw the cards in `area` and record where they are.
pub fn draw(frame: &mut Frame, app: &App, area: Rect, theme: Theme, hits: &mut Hits) {
    let mode = mode(area);
    let (cards, marks) = match mode {
        Mode::Side => side_by_side(area),
        Mode::Stacked | Mode::Lines => stacked(area),
    };
    for (card, rect) in CARDS.into_iter().zip(cards) {
        let spec = spec(app, card, rect.width.saturating_sub(2), theme);
        if mode == Mode::Lines {
            let at = CARDS.iter().position(|each| *each == card).unwrap_or(0);
            let row = Rect::new(
                area.x,
                area.y.saturating_add(u16::try_from(at).unwrap_or(0)),
                area.width,
                1,
            );
            card::draw_one_line(frame, row, &spec, theme);
            hits.main.push(row, MainTarget::Card(card));
            continue;
        }
        hits.main.push(rect, MainTarget::Card(card));
        for (area, at) in card::draw(frame, rect, &spec, app.chosen == card, theme) {
            hits.main.push(area, MainTarget::Line(card, at));
        }
    }
    if mode == Mode::Lines {
        return;
    }
    for mark in marks {
        let (text, row) = if mode == Mode::Side {
            (
                FROM_TO,
                Rect::new(
                    mark.x,
                    mark.y.saturating_add(mark.height.saturating_div(2)),
                    mark.width,
                    1,
                ),
            )
        } else {
            (
                DOWN,
                Rect::new(
                    mark.x.saturating_add(mark.width.saturating_div(2)),
                    mark.y,
                    1,
                    1,
                ),
            )
        };
        frame.render_widget(Paragraph::new(text).style(theme.secondary()), row);
    }
}
