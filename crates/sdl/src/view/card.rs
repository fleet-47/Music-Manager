//! One stage card: what it shows from top to bottom, from a [`CardSpec`] the home screen builds
//! out of the state.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Paragraph, Sparkline, Wrap};
use sdl_core::words::thousands;

use super::bar::Bar;
use super::digits::{self, BigNumber};
use crate::theme::Theme;

/// No-break space: keeps a glyph, its number and its word on one line when a row wraps.
const NBSP: char = '\u{a0}';

/// A count in thousands: `2,117`.
#[must_use]
pub fn num(n: u64) -> String {
    thousands(usize::try_from(n).unwrap_or(usize::MAX))
}

/// One state of a card: a glyph and a number, and the word the chosen card adds.
#[derive(Debug, Clone)]
pub struct Count {
    /// The state's glyph.
    pub glyph: &'static str,
    /// How many songs are in it.
    pub songs: u64,
    /// The word the chosen card shows beside the number.
    pub word: &'static str,
    /// The glyph's colour role.
    pub style: Style,
}

/// One line of a card's list: a source or a destination.
#[derive(Debug, Clone)]
pub struct LineSpec {
    /// Whether the keyboard is on the line.
    pub selected: bool,
    /// The kind glyph.
    pub glyph: &'static str,
    /// The glyph's colour role.
    pub glyph_style: Style,
    /// The name; it wraps when it is long.
    pub name: String,
    /// The number shown after the name.
    pub total: String,
    /// The small bar's parts.
    pub parts: Vec<(u64, Style)>,
    /// What the small bar is out of.
    pub bar_total: u64,
    /// The trailing mark and its style.
    pub mark: Option<(String, Style)>,
}

/// What one card shows.
#[derive(Debug, Clone)]
pub struct CardSpec {
    /// The name in the border.
    pub name: String,
    /// The large total.
    pub total: u64,
    /// The states, in order.
    pub counts: Vec<Count>,
    /// The parts of the bar split by state.
    pub bar: Vec<(u64, Style)>,
    /// What the bar is out of.
    pub bar_total: u64,
    /// Whether the card waits for the owner (held or failed songs).
    pub waits: bool,
    /// Whether the card's stage has work in hand.
    pub runs: bool,
    /// The mark on the border's right.
    pub mark: Option<Line<'static>>,
    /// The rate and time left, on the right of what is in hand.
    pub rate: Option<String>,
    /// Songs finished in each of the last minutes, for the rate graph.
    pub graph: Vec<u64>,
    /// What is in hand, one line each, or the storage meter: under the bar.
    pub hand: Vec<Line<'static>>,
    /// One line per source or destination.
    pub lines: Vec<LineSpec>,
    /// What the keys do here, as key and words.
    pub keys: Vec<(&'static str, &'static str)>,
}

/// The states as one wrapped paragraph; the chosen card adds the words.
fn states(spec: &CardSpec, chosen: bool, theme: Theme) -> Paragraph<'static> {
    let mut spans: Vec<Span<'static>> = Vec::new();
    for (at, count) in spec.counts.iter().enumerate() {
        if at > 0 {
            spans.push(Span::raw("  "));
        }
        spans.push(Span::styled(count.glyph, count.style));
        spans.push(Span::styled(
            format!("{NBSP}{}", num(count.songs)),
            theme.emphasis(),
        ));
        if chosen {
            let word = count.word.replace(' ', &NBSP.to_string());
            spans.push(Span::styled(format!("{NBSP}{word}"), theme.secondary()));
        }
    }
    Paragraph::new(Line::from(spans)).wrap(Wrap { trim: true })
}

/// What the keys do here, wrapped: the chosen card puts the key before each action. An action
/// stays on one line.
fn keys(spec: &CardSpec, chosen: bool, theme: Theme) -> Paragraph<'static> {
    let mut spans: Vec<Span<'static>> = Vec::new();
    for (at, (key, word)) in spec.keys.iter().enumerate() {
        if at > 0 {
            spans.push(Span::raw("  "));
        }
        let word = word.replace(' ', &NBSP.to_string());
        if chosen {
            spans.push(Span::styled(format!("{key}{NBSP}"), theme.emphasis()));
        }
        spans.push(Span::styled(word, theme.secondary()));
    }
    Paragraph::new(Line::from(spans)).wrap(Wrap { trim: true })
}

/// Width of a small bar on a line.
const LINE_BAR: u16 = 8;

/// The width of a text in columns.
fn width(text: &str) -> u16 {
    u16::try_from(Line::raw(text).width()).unwrap_or(u16::MAX)
}

/// The columns of a card's list: the widest total and mark decide, the name takes the rest.
#[derive(Debug, Clone, Copy)]
struct Columns {
    total: u16,
    mark: u16,
    name: u16,
}

fn columns(lines: &[LineSpec], width_of_list: u16) -> Columns {
    let total = lines
        .iter()
        .map(|line| width(&line.total))
        .max()
        .unwrap_or(0);
    let mark = lines
        .iter()
        .filter_map(|line| line.mark.as_ref().map(|(mark, _)| width(mark)))
        .max()
        .unwrap_or(0);
    // The marker and the glyph with a space after each, and the gaps between the columns.
    let fixed = 4_u16
        .saturating_add(total)
        .saturating_add(1)
        .saturating_add(LINE_BAR)
        .saturating_add(1)
        .saturating_add(mark);
    Columns {
        total,
        mark,
        name: width_of_list.saturating_sub(fixed).max(1),
    }
}

fn name_of(line: &LineSpec, theme: Theme) -> Paragraph<'_> {
    Paragraph::new(line.name.as_str())
        .style(theme.body())
        .wrap(Wrap { trim: true })
}

/// Rows a line takes: its name wrapped.
fn line_rows(line: &LineSpec, columns: Columns, theme: Theme) -> u16 {
    u16::try_from(name_of(line, theme).line_count(columns.name))
        .unwrap_or(1)
        .max(1)
}

/// Draw the first `shown` lines from `area`'s top, `gap` rows apart; the rows used.
fn draw_lines(
    frame: &mut Frame,
    area: Rect,
    lines: &[LineSpec],
    (shown, gap): (usize, u16),
    columns: Columns,
    theme: Theme,
    mut record: impl FnMut(Rect, usize),
) -> u16 {
    let mut y = area.y;
    for (at, line) in lines.iter().enumerate().take(shown) {
        if at > 0 {
            y = y.saturating_add(gap);
        }
        let rows = line_rows(line, columns, theme);
        record(Rect::new(area.x, y, area.width, rows), at);
        if line.selected {
            frame.render_widget(
                Line::styled("›", theme.emphasis()),
                Rect::new(area.x, y, 1, 1),
            );
        }
        frame.render_widget(
            Line::styled(line.glyph, line.glyph_style),
            Rect::new(area.x.saturating_add(2), y, 1, 1),
        );
        let name_x = area.x.saturating_add(4);
        let name = if line.selected {
            name_of(line, theme).style(theme.body().bold())
        } else {
            name_of(line, theme)
        };
        frame.render_widget(name, Rect::new(name_x, y, columns.name, rows));
        let total_x = name_x.saturating_add(columns.name);
        frame.render_widget(
            Line::styled(line.total.as_str(), theme.emphasis()).right_aligned(),
            Rect::new(total_x, y, columns.total, 1),
        );
        let bar_x = total_x.saturating_add(columns.total).saturating_add(1);
        frame.render_widget(
            Bar {
                parts: line.parts.clone(),
                total: line.bar_total,
                unfilled: theme.unfilled(),
            },
            Rect::new(bar_x, y, LINE_BAR, 1),
        );
        if let Some((mark, style)) = &line.mark {
            let mark_x = bar_x.saturating_add(LINE_BAR).saturating_add(1);
            frame.render_widget(
                Line::styled(mark.as_str(), *style),
                Rect::new(mark_x, y, columns.mark, 1),
            );
        }
        y = y.saturating_add(rows);
    }
    y.saturating_sub(area.y)
}

/// How much of what is in hand a card shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HandShown {
    /// None of it.
    Not,
    /// The first line, and how many more there are.
    Summed,
    /// One line each.
    Full,
}

/// What a card with `room` rows left under its bar shows of the parts that can be dropped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Plan {
    /// What is in hand.
    hand: HandShown,
    /// Rows of the rate graph; none drops it.
    graph: u16,
    /// How many lines are listed.
    lines: usize,
    /// Whether the list's last row says how many more there are.
    more: bool,
    /// Blank rows between two lines of the list.
    gap: u16,
    /// Whether a blank row sets the list apart from what is above it.
    apart: bool,
}

/// The rows each part asks for.
#[derive(Debug, Clone, Copy)]
struct Asks {
    /// What is in hand summed up, and in full; none when there is nothing.
    summed: u16,
    full: u16,
    /// Whether there is a rate graph, and the most rows it may grow to.
    graph: bool,
    graph_most: u16,
}

/// Whole parts drop in this order: the rate graph, then the lines, then what is in hand; what
/// is in hand is summed up on its first row before it drops. When not every line fits, the last
/// row of the list says how many more there are. Rows to spare go, in order, to a blank row
/// between the lines of the list, to what is in hand in full, to a taller rate graph, and to a
/// blank row above the list. The graph stays straight under the rate it draws.
fn plan(room: u16, asks: Asks, heights: &[u16]) -> Plan {
    let all = heights
        .iter()
        .fold(0_u16, |sum, rows| sum.saturating_add(*rows));
    let hand = if asks.summed > 0 {
        HandShown::Summed
    } else {
        HandShown::Not
    };
    let nothing = Plan {
        hand: HandShown::Not,
        graph: 0,
        lines: 0,
        more: false,
        gap: 0,
        apart: false,
    };
    if asks.summed > room {
        return nothing;
    }
    if asks.summed.saturating_add(all) > room {
        // The list takes what is left, and its last row says how many lines it leaves out.
        let left = room.saturating_sub(asks.summed).saturating_sub(1);
        if left == 0 {
            return Plan { hand, ..nothing };
        }
        let mut used = 0_u16;
        let mut lines = 0_usize;
        for rows in heights {
            if used.saturating_add(*rows) > left {
                break;
            }
            used = used.saturating_add(*rows);
            lines = lines.saturating_add(1);
        }
        return Plan {
            hand,
            lines,
            more: true,
            ..nothing
        };
    }
    let mut spare = room.saturating_sub(asks.summed).saturating_sub(all);
    let mut plan = Plan {
        hand,
        lines: heights.len(),
        ..nothing
    };
    let gaps = u16::try_from(heights.len().saturating_sub(1)).unwrap_or(u16::MAX);
    if gaps > 0 && gaps <= spare {
        plan.gap = 1;
        spare = spare.saturating_sub(gaps);
    }
    let more_hand = asks.full.saturating_sub(asks.summed);
    if asks.summed > 0 && more_hand <= spare {
        plan.hand = HandShown::Full;
        spare = spare.saturating_sub(more_hand);
    }
    if asks.graph && spare > 0 {
        plan.graph = spare.min(asks.graph_most.max(1));
        spare = spare.saturating_sub(plan.graph);
    }
    plan.apart = spare > 0 && plan.lines > 0 && (plan.graph > 0 || plan.hand != HandShown::Not);
    plan
}

/// The card's frame: its border tells the card's state, its name is in the border and the mark on
/// the border's right.
fn frame_of(spec: &CardSpec, chosen: bool, theme: Theme) -> Block<'static> {
    let (border_type, border_style) = if spec.waits {
        (
            if chosen {
                BorderType::Thick
            } else {
                BorderType::Double
            },
            theme.attention(),
        )
    } else {
        (
            if chosen {
                BorderType::Thick
            } else {
                BorderType::Plain
            },
            if spec.runs {
                theme.running()
            } else if chosen {
                theme.border_focus()
            } else {
                theme.border()
            },
        )
    };
    let name = if chosen {
        format!("› {}", spec.name)
    } else {
        spec.name.clone()
    };
    let block = Block::bordered()
        .border_type(border_type)
        .border_style(border_style)
        .style(if chosen {
            theme.selected()
        } else {
            Style::new()
        })
        .title(Line::styled(name, theme.heading()));
    match &spec.mark {
        Some(mark) => block.title(mark.clone().right_aligned()),
        None => block,
    }
}

/// Rows inside a card from which the total is drawn large.
const BIG_FROM: u16 = 16;

/// Draw the large total at the top of `inner`: large digits when the card has the rows and the
/// width for them, else bold text. The rows it took.
fn draw_total(frame: &mut Frame, inner: Rect, total: u64, theme: Theme) -> u16 {
    let digits = num(total);
    let big = BigNumber {
        text: &digits,
        style: theme.emphasis(),
    };
    let big_width = big.width();
    // The word "songs" follows the number on its last row.
    let word_width = 6;
    if inner.height >= BIG_FROM && big_width.saturating_add(word_width) <= inner.width {
        frame.render_widget(big, Rect::new(inner.x, inner.y, big_width, digits::ROWS));
        frame.render_widget(
            Line::styled("songs", theme.secondary()),
            Rect::new(
                inner.x.saturating_add(big_width).saturating_add(1),
                inner.y.saturating_add(digits::ROWS.saturating_sub(1)),
                word_width.saturating_sub(1),
                1,
            ),
        );
        return digits::ROWS;
    }
    let line = Line::from(vec![
        Span::styled(digits, theme.emphasis().bold()),
        Span::styled(" songs", theme.secondary()),
    ]);
    frame.render_widget(line, Rect { height: 1, ..inner });
    1
}

/// The parts every card shows: the total, the states and the bar. The row under the bar.
fn draw_head(frame: &mut Frame, inner: Rect, spec: &CardSpec, chosen: bool, theme: Theme) -> u16 {
    let total_rows = draw_total(frame, inner, spec.total, theme);
    let paragraph = states(spec, chosen, theme);
    let state_rows = u16::try_from(paragraph.line_count(inner.width)).unwrap_or(u16::MAX);
    let below = inner.y.saturating_add(total_rows);
    let shown = state_rows.min(inner.bottom().saturating_sub(below));
    frame.render_widget(paragraph, Rect::new(inner.x, below, inner.width, shown));
    let bar_y = below.saturating_add(shown);
    if bar_y < inner.bottom() {
        frame.render_widget(
            Bar {
                parts: spec.bar.clone(),
                total: spec.bar_total,
                unfilled: theme.unfilled(),
            },
            Rect::new(inner.x, bar_y, inner.width, 1),
        );
    }
    bar_y.saturating_add(1)
}

/// What is in hand in the width the rate leaves: summed up (its first line and how many more
/// there are) and in full (one line each), each with the rows it takes.
struct Hand {
    summed: (Paragraph<'static>, u16),
    full: (Paragraph<'static>, u16),
}

fn rows_of(paragraph: Paragraph<'static>, width: u16) -> (Paragraph<'static>, u16) {
    let rows = u16::try_from(paragraph.line_count(width))
        .unwrap_or(u16::MAX)
        .max(1);
    (paragraph, rows)
}

fn hand_of(spec: &CardSpec, width_left: u16, theme: Theme) -> Option<Hand> {
    (!spec.hand.is_empty() || spec.rate.is_some()).then(|| {
        let full = Paragraph::new(spec.hand.clone()).wrap(Wrap { trim: true });
        let more = spec.hand.len().saturating_sub(1);
        let summed = match spec.hand.first() {
            Some(first) if more > 0 => {
                let mut line = first.clone();
                line.push_span(Span::styled(format!(" +{more} more"), theme.secondary()));
                Paragraph::new(line).wrap(Wrap { trim: true })
            }
            _ => full.clone(),
        };
        Hand {
            summed: rows_of(summed, width_left),
            full: rows_of(full, width_left),
        }
    })
}

/// Rows of a card's inside for each row its rate graph may grow to.
const GRAPH_SHARE: u16 = 8;

/// Draw `spec` in `rect`; the places the lines were drawn, for the mouse.
pub fn draw(
    frame: &mut Frame,
    rect: Rect,
    spec: &CardSpec,
    chosen: bool,
    theme: Theme,
) -> Vec<(Rect, usize)> {
    let block = frame_of(spec, chosen, theme);
    let inner = block.inner(rect);
    frame.render_widget(block, rect);
    if inner.is_empty() {
        return Vec::new();
    }
    let mut top = draw_head(frame, inner, spec, chosen, theme);
    // What is left is shared out whole parts at a time.
    let mut room = inner.bottom().saturating_sub(top);
    let keys = keys(spec, chosen, theme);
    let key_rows = if spec.keys.is_empty() {
        0
    } else {
        u16::try_from(keys.line_count(inner.width)).unwrap_or(u16::MAX)
    };
    if key_rows > 0 && key_rows <= room {
        room = room.saturating_sub(key_rows);
        let at = inner.bottom().saturating_sub(key_rows);
        frame.render_widget(keys, Rect::new(inner.x, at, inner.width, key_rows));
    }
    // What is in hand takes the width the rate leaves; the rate is on the right of its first row.
    let rate_width = spec
        .rate
        .as_ref()
        .map_or(0, |rate| width(rate).saturating_add(1));
    let hand_width = inner.width.saturating_sub(rate_width).max(1);
    let hand = hand_of(spec, hand_width, theme);
    let columns = columns(&spec.lines, inner.width);
    let heights: Vec<u16> = spec
        .lines
        .iter()
        .map(|line| line_rows(line, columns, theme))
        .collect();
    let asks = Asks {
        summed: hand.as_ref().map_or(0, |hand| hand.summed.1),
        full: hand.as_ref().map_or(0, |hand| hand.full.1),
        graph: !spec.graph.is_empty(),
        graph_most: inner.height.checked_div(GRAPH_SHARE).unwrap_or(1),
    };
    // The list starts at the first line that keeps the line the keyboard is on in view.
    let selected = spec
        .lines
        .iter()
        .position(|line| line.selected)
        .unwrap_or(0);
    let mut first = 0_usize;
    let mut plan = plan(room, asks, &heights);
    while selected >= first.saturating_add(plan.lines) && first < selected {
        first = first.saturating_add(1);
        plan = self::plan(room, asks, heights.get(first..).unwrap_or_default());
    }
    let shown = hand.and_then(|hand| match plan.hand {
        HandShown::Not => None,
        HandShown::Summed => Some(hand.summed),
        HandShown::Full => Some(hand.full),
    });
    let shown_hand = shown.is_some();
    if let Some((paragraph, rows)) = shown {
        frame.render_widget(paragraph, Rect::new(inner.x, top, hand_width, rows));
        if let Some(rate) = &spec.rate {
            frame.render_widget(
                Line::styled(rate.as_str(), theme.secondary()).right_aligned(),
                Rect::new(inner.x, top, inner.width, 1),
            );
        }
        top = top.saturating_add(rows);
    }
    if plan.graph > 0 {
        frame.render_widget(
            Sparkline::default()
                .data(spec.graph.iter().copied())
                .style(theme.running()),
            Rect::new(inner.x, top, inner.width, plan.graph),
        );
        top = top.saturating_add(plan.graph);
    }
    if plan.apart && plan.lines > 0 && (shown_hand || plan.graph > 0) {
        top = top.saturating_add(1);
    }
    let mut places = Vec::new();
    let used = draw_lines(
        frame,
        Rect::new(inner.x, top, inner.width, room),
        spec.lines.get(first..).unwrap_or_default(),
        (plan.lines, plan.gap),
        columns,
        theme,
        |area, at| places.push((area, first.saturating_add(at))),
    );
    if plan.more {
        let hidden = spec.lines.len().saturating_sub(plan.lines);
        frame.render_widget(
            Line::styled(format!("… {hidden} more"), theme.secondary()),
            Rect::new(inner.x, top.saturating_add(used), inner.width, 1),
        );
    }
    places
}

/// The card as one line: its name, total, bar and the one mark that matters.
pub fn draw_one_line(frame: &mut Frame, rect: Rect, spec: &CardSpec, theme: Theme) {
    let mark_w = spec
        .mark
        .as_ref()
        .map_or(0, |mark| u16::try_from(mark.width()).unwrap_or(0));
    let [name, total, _, bar, _, mark] = Layout::horizontal([
        Constraint::Length(13),
        Constraint::Length(7),
        Constraint::Length(1),
        Constraint::Fill(1),
        Constraint::Length(1),
        Constraint::Length(mark_w),
    ])
    .areas(rect);
    frame.render_widget(Line::styled(spec.name.as_str(), theme.heading()), name);
    frame.render_widget(
        Line::styled(num(spec.total), theme.emphasis()).right_aligned(),
        total,
    );
    frame.render_widget(
        Bar {
            parts: spec.bar.clone(),
            total: spec.bar_total,
            unfilled: theme.unfilled(),
        },
        bar,
    );
    if let Some(line) = &spec.mark {
        frame.render_widget(line, mark);
    }
}
