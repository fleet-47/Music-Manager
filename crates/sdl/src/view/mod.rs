//! Drawing: the home screen's three cards, the footer and the popups, from the state and the
//! app's view state alone.

pub mod bar;
mod card;
mod digits;
mod footer;
mod home;
pub mod popups;

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::widgets::{Block, Paragraph, Wrap};

use crate::app::{App, Hits};
use crate::theme::Theme;

/// Draw one frame: the background, the cards above the footer, the footer and the popups, and
/// record what was drawn for the mouse. Answers the frame of the popup on top, for an effect to
/// play over.
pub fn draw(frame: &mut Frame, app: &mut App, theme: Theme) -> Option<Rect> {
    let area = frame.area();
    frame.render_widget(Block::new().style(theme.background()), area);
    let mut hits = Hits::default();
    // The tools say their piece on the first rows; the cards take the rest above the footer.
    let rows = match app.tools_banner() {
        Some(said) => {
            let paragraph = Paragraph::new(said)
                .style(theme.attention())
                .wrap(Wrap { trim: true });
            let rows = u16::try_from(paragraph.line_count(area.width)).unwrap_or(u16::MAX);
            let rows = rows.min(area.height.saturating_sub(1));
            frame.render_widget(
                paragraph,
                Rect {
                    height: rows,
                    ..area
                },
            );
            rows
        }
        None => 0,
    };
    let above = Rect {
        y: area.y.saturating_add(rows),
        height: area.height.saturating_sub(1).saturating_sub(rows),
        ..area
    };
    home::draw(frame, app, above, theme, &mut hits);
    footer::draw(frame, app, theme, &mut hits);
    let top = popups::draw(frame, app, theme, &mut hits);
    app.hits = hits;
    top
}
