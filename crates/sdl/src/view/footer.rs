//! The footer: the keys valid now, one row at the bottom. Each key is recorded as a place to
//! click.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};

use crate::app::{App, Hits};
use crate::keys::Hint;
use crate::theme::Theme;

/// The gap between two keys.
const GAP: u16 = 2;

fn width(hint: &Hint) -> u16 {
    u16::try_from(
        hint.key
            .chars()
            .count()
            .saturating_add(1)
            .saturating_add(hint.words.chars().count()),
    )
    .unwrap_or(u16::MAX)
}

/// The hints that fit in `room` columns: when not all do, the keys that only move the keyboard
/// go first, then the last of the general ones, then the last of the chosen card's; the
/// essential ones stay.
fn fitting(mut hints: Vec<Hint>, room: u16) -> Vec<Hint> {
    let total = |hints: &[Hint]| {
        hints.iter().enumerate().fold(0_u16, |sum, (at, hint)| {
            sum.saturating_add(width(hint))
                .saturating_add(if at > 0 { GAP } else { 0 })
        })
    };
    while total(&hints) > room {
        let Some(at) = hints
            .iter()
            .rposition(|hint| hint.navigation)
            .or_else(|| {
                hints
                    .iter()
                    .rposition(|hint| !hint.essential && !hint.stage)
            })
            .or_else(|| hints.iter().rposition(|hint| !hint.essential))
        else {
            break;
        };
        hints.remove(at);
    }
    hints
}

/// Draw the footer on the bottom row.
pub fn draw(frame: &mut Frame, app: &App, theme: Theme, hits: &mut Hits) {
    let area = frame.area();
    if area.height == 0 {
        return;
    }
    let row = Rect::new(area.x, area.bottom().saturating_sub(1), area.width, 1);
    let mut x = row.x;
    let mut spans: Vec<Span<'static>> = Vec::new();
    for hint in fitting(app.hints(), row.width) {
        let wide = width(&hint);
        hits.footer.push(Rect::new(x, row.y, wide, 1), hint.code);
        x = x.saturating_add(wide).saturating_add(GAP);
        spans.push(Span::styled(format!("{} ", hint.key), theme.emphasis()));
        spans.push(Span::styled(hint.words, theme.secondary()));
        spans.push(Span::raw("  "));
    }
    frame.render_widget(Line::from(spans), row);
}
