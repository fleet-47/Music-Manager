//! The home screen: the three stage cards and what lies between them.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use sdl_core::{DestinationKind, DestinationLine, Finished, Format, WantedSong};

use super::bar;
use super::card::{self, CardSpec, Count, Headline, LineSpec};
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
fn spec(app: &App, card: Card, theme: Theme) -> CardSpec {
    match card {
        Card::Sources => sources_spec(app, theme),
        Card::Library => library_spec(app, theme),
        Card::Destinations => destinations_spec(app, theme),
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

/// The chosen library's summary, when the state lists it.
fn chosen_library(app: &App) -> Option<&sdl_core::LibrarySummary> {
    app.state
        .libraries
        .iter()
        .find(|each| each.id == app.state.chosen)
}

/// Whether the chosen library's folder is missing, so nothing downloads into it.
fn library_missing(app: &App) -> bool {
    chosen_library(app).is_some_and(|library| !library.reachable)
}

/// The Sources card: the songs the ticked sources name, by state, and a line for each source.
fn sources_spec(app: &App, theme: Theme) -> CardSpec {
    let sources = &app.state.sources;
    let counts = sources.counts;
    let listing = sources.lines.iter().any(|line| line.being_listed);
    let downloading = !sources.in_hand.is_empty();
    let mut border = Vec::new();
    if downloading {
        border.push(Span::styled(
            format!(
                "{} {} downloading",
                app.spinner(),
                card::num(u64::try_from(sources.in_hand.len()).unwrap_or(u64::MAX))
            ),
            theme.running(),
        ));
    } else if listing {
        border.push(Span::styled(
            format!("{} listing", app.spinner()),
            theme.running(),
        ));
    } else if sources.downloads_paused && counts.queued > 0 {
        border.push(Span::styled("‖ paused · s resume", theme.attention()));
    }
    if counts.held > 0 {
        border.push(Span::styled(
            format!("{} {}", glyph::HELD, card::num(counts.held)),
            theme.attention(),
        ));
    }
    let empty = sources.total() == 0 && sources.lines.is_empty() && !downloading;
    CardSpec {
        name: "Sources".to_owned(),
        headline: Headline {
            done: counts.downloaded,
            of: sources.total(),
            words: "in library".to_owned(),
        },
        empty: empty.then(|| "⏎ sign in and pick lists · p paste a link".to_owned()),
        waits: counts.held > 0,
        runs: downloading || listing,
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
        mark: border,
        rate: rate_text(
            &sources.finished,
            counts.queued,
            downloading && !sources.downloads_paused,
        ),
        graph: rate::graph(&sources.finished),
        graph_live: downloading,
        hand: sources_hand(app, theme),
        lines: source_lines(app, theme),
    }
}

/// The Library card: the chosen library's songs by genre state.
fn library_spec(app: &App, theme: Theme) -> CardSpec {
    let library = &app.state.library;
    let genres = library.genres;
    let name = chosen_library(app).map_or_else(
        || "Library ▾".to_owned(),
        |chosen| format!("Library · {} ▾", chosen.name),
    );
    let missing = library_missing(app);
    let mut border = Vec::new();
    if library.reading {
        border.push(Span::styled(
            format!("{} reading library", app.spinner()),
            theme.running(),
        ));
    }
    if missing {
        border.push(Span::styled("⚠ folder not found", theme.attention()));
    }
    if library.in_hand.is_some() {
        border.push(Span::styled("♪ genres", theme.running()));
        if let Some(per_minute) = rate::per_minute(&library.finished) {
            border.push(Span::styled(rate::rate_words(per_minute), theme.running()));
        }
    }
    // The rate is on the border; the row of what is in hand keeps the time left.
    let left = library
        .in_hand
        .as_ref()
        .and_then(|_| rate::time_left(&library.finished, genres.waiting))
        .map(rate::left_words);
    CardSpec {
        name,
        headline: Headline {
            done: genres.has,
            of: library.total(),
            words: "have genres".to_owned(),
        },
        empty: (library.total() == 0).then(|| "Songs land here as they download".to_owned()),
        waits: missing,
        runs: library.in_hand.is_some() || library.reading,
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
        mark: border,
        rate: left,
        graph: rate::graph(&library.finished),
        graph_live: library.in_hand.is_some(),
        hand: library
            .in_hand
            .iter()
            .map(|song| song_line(song, theme))
            .collect(),
        lines: Vec::new(),
    }
}

/// The destination line the card's head is about: the one a sync out copies to while it runs,
/// else the one the keyboard is on.
fn head_line(app: &App) -> Option<&DestinationLine> {
    let card = &app.state.destinations;
    card.sync_out
        .as_ref()
        .and_then(|progress| {
            card.lines
                .iter()
                .find(|line| line.destination.id == progress.destination)
        })
        .or_else(|| app.destination_index().and_then(|at| card.lines.get(at)))
}

/// What the Destinations card has in hand: while a sync out runs, where it copies, how far it
/// has got, the format, and the songs whose files are being written; else the chosen player's
/// storage meter.
fn destinations_hand(
    app: &App,
    chosen: Option<&DestinationLine>,
    theme: Theme,
) -> Vec<Line<'static>> {
    let card = &app.state.destinations;
    if let Some(progress) = &card.sync_out {
        let name = chosen.map_or_else(String::new, |line| format!(" to {}", line.destination.name));
        let format = chosen
            .and_then(|line| line.choice.format)
            .map(|format| format!(" · {}", Format::device_label(Some(format))))
            .unwrap_or_default();
        let mut hand = vec![Line::styled(
            format!(
                "{} Copying{name} · {}\u{a0}of\u{a0}{}{format}",
                app.spinner(),
                card::num(progress.done),
                card::num(progress.total)
            ),
            theme.running(),
        )];
        hand.extend(progress.in_hand.iter().map(|song| song_line(song, theme)));
        return hand;
    }
    chosen
        .filter(|line| line.destination.kind == DestinationKind::Player)
        .and_then(|line| meter(line, theme))
        .into_iter()
        .collect()
}

/// The Destinations card: the chosen destination's numbers and a line for every destination.
fn destinations_spec(app: &App, theme: Theme) -> CardSpec {
    let card = &app.state.destinations;
    let chosen = head_line(app);
    let (total, present, to_copy) = chosen.map_or((0, 0, 0), |line| {
        (line.songs_in_selection, line.songs_there, line.to_copy())
    });
    let to_write = card.sync_out.as_ref().map_or(to_copy, |progress| {
        progress.total.saturating_sub(progress.done)
    });
    let hand = destinations_hand(app, chosen, theme);
    let lines = card
        .lines
        .iter()
        .enumerate()
        .map(|(at, line)| destination_line(app, at, line, theme))
        .collect();
    CardSpec {
        name: "Destinations".to_owned(),
        headline: Headline {
            done: present,
            of: total,
            words: chosen.map_or_else(String::new, |line| format!("on {}", line.destination.name)),
        },
        empty: card
            .lines
            .is_empty()
            .then(|| "Plug in a player, or ⏎ to choose a folder".to_owned()),
        waits: false,
        runs: card.sync_out_running,
        bar: vec![(present, theme.done())],
        bar_total: total,
        counts: vec![
            count(glyph::DONE, present, "there", theme.done()),
            count(glyph::WAITING, to_copy, "to copy", theme.secondary()),
        ],
        rate: rate_text(&card.finished, to_write, card.sync_out_running),
        graph: rate::graph(&card.finished),
        graph_live: card.sync_out_running,
        mark: destinations_mark(app, theme),
        hand,
        lines,
    }
}

/// One destination's line: its kind glyph, name and format, songs it is sent with the bar of
/// those there, and what is to copy or when it was last synced.
fn destination_line(app: &App, at: usize, line: &DestinationLine, theme: Theme) -> LineSpec {
    let (glyph, glyph_style) = match (line.destination.kind, line.plugged_in) {
        (DestinationKind::Folder, _) => (glyph::FOLDER, theme.secondary()),
        (DestinationKind::Player, true) => (glyph::PLUGGED_IN, theme.done()),
        (DestinationKind::Player, false) => (glyph::AWAY, theme.secondary()),
    };
    // A player that is away cannot be copied to: its line says when it was last synced.
    let reachable = line.plugged_in || line.destination.kind == DestinationKind::Folder;
    let copying = app
        .state
        .destinations
        .sync_out
        .as_ref()
        .is_some_and(|progress| progress.destination == line.destination.id);
    let mark = if copying {
        Some((app.spinner().to_owned(), theme.running()))
    } else if reachable && line.to_copy() > 0 {
        Some((
            format!("{} {}", glyph::WAITING, card::num(line.to_copy())),
            theme.secondary(),
        ))
    } else {
        line.last_sync
            .map(|at| (crate::fmt::ago(at, crate::fmt::now()), theme.secondary()))
    };
    LineSpec {
        selected: app.destination_index() == Some(at),
        glyph,
        glyph_style,
        name: player_label(app, line),
        tag: line
            .choice
            .format
            .map(|format| Format::device_label(Some(format)).to_owned()),
        total: card::num(line.songs_in_selection),
        parts: vec![(line.songs_there, theme.done())],
        bar_total: line.songs_in_selection,
        mark,
    }
}

/// `17/min ◷ 3 m` for a card's finished counts, when songs have finished lately; the time left
/// only while the stage runs.
fn rate_text(finished: &Finished, to_do: u64, running: bool) -> Option<String> {
    rate::per_minute(finished).map(|per_minute| {
        let left = running.then(|| rate::time_left(finished, to_do)).flatten();
        rate::words(per_minute, left)
    })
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

/// What the Sources card has in hand: the sources being listed, the missing library folder that
/// keeps downloads waiting, and the songs the download stage has in hand, one per line.
fn sources_hand(app: &App, theme: Theme) -> Vec<Line<'static>> {
    let sources = &app.state.sources;
    let mut hand: Vec<Line<'static>> = sources
        .lines
        .iter()
        .filter(|line| line.being_listed)
        .map(|line| {
            let far = match line.listed {
                Some(sdl_core::Listed {
                    entries,
                    of: Some(of),
                }) => format!(" · {} of {}", card::num(entries), card::num(of)),
                Some(sdl_core::Listed { entries, of: None }) => {
                    format!(" · {} so far", card::num(entries))
                }
                None => String::new(),
            };
            Line::styled(format!("Listing {}{far}", line.name), theme.running())
        })
        .collect();
    if let Some(library) = chosen_library(app).filter(|library| !library.reachable) {
        hand.push(Line::styled(
            format!(
                "Downloads wait: the folder of {} was not found",
                library.name
            ),
            theme.attention(),
        ));
    }
    hand.extend(sources.in_hand.iter().map(|song| song_line(song, theme)));
    hand
}

/// The Destinations border's mark: an eject running, a sync out running, or the plugged-in
/// player.
fn destinations_mark(app: &App, theme: Theme) -> Vec<Span<'static>> {
    let card = &app.state.destinations;
    if app.state.ejecting {
        let name = app
            .ejecting
            .as_ref()
            .map(|name| format!(" {name}"))
            .unwrap_or_default();
        return vec![Span::styled(format!("⏏ ejecting{name}…"), theme.running())];
    }
    if card.sync_out_running {
        return vec![Span::styled(
            format!("{} copying", app.spinner()),
            theme.running(),
        )];
    }
    card.lines
        .iter()
        .find(|line| line.plugged_in && line.destination.kind == DestinationKind::Player)
        .map(|player| {
            Span::styled(
                format!("{} {}", glyph::PLUGGED_IN, player.destination.name),
                theme.done(),
            )
        })
        .into_iter()
        .collect()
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

/// One line per source: its kind glyph, name, total, small bar and trailing mark: the held
/// count, else the done tick, and when it was last synced.
fn source_lines(app: &App, theme: Theme) -> Vec<LineSpec> {
    let now = crate::fmt::now();
    app.state
        .sources
        .lines
        .iter()
        .map(|line| {
            let counts = line.counts;
            let kind = glyph::source(line.kind);
            let ago = line.last_sync.map(|at| crate::fmt::ago(at, now));
            let mark = if counts.held > 0 {
                Some((
                    format!("{} {}", glyph::HELD, card::num(counts.held)),
                    theme.attention(),
                ))
            } else if counts.total() > 0 && counts.downloaded == counts.total() {
                let text = ago.as_ref().map_or_else(
                    || glyph::DONE.to_owned(),
                    |ago| format!("{} {ago}", glyph::DONE),
                );
                Some((text, theme.done()))
            } else {
                ago.map(|ago| (ago, theme.secondary()))
            };
            LineSpec {
                selected: app.source.as_ref() == Some(&line.id),
                glyph: kind,
                glyph_style: theme.secondary(),
                name: line.name.clone(),
                tag: None,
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
        let spec = spec(app, card, theme);
        let chosen = app.chosen == card;
        if mode == Mode::Lines {
            let at = CARDS.iter().position(|each| *each == card).unwrap_or(0);
            let row = Rect::new(
                area.x,
                area.y.saturating_add(u16::try_from(at).unwrap_or(0)),
                area.width,
                1,
            );
            card::draw_one_line(frame, row, &spec, chosen, theme);
            hits.main.push(row, MainTarget::Card(card));
            continue;
        }
        hits.main.push(rect, MainTarget::Card(card));
        for (area, at) in card::draw(frame, rect, &spec, chosen, theme) {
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
