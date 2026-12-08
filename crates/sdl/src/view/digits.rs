//! The large total (F1): digits four rows tall in a rounded bold face, drawn with sextants and
//! smooth wedges (Symbols for Legacy Computing) so curves and diagonals have smooth edges. A small
//! widget of our own, like the bar. The shapes were traced once from SF Pro Rounded Bold, tabular,
//! cell by cell, and are kept here as text.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::widgets::Widget;

/// Rows a large number takes.
pub const ROWS: u16 = 4;

/// The four rows of a character; digits are five columns wide with their spacing inside, the
/// comma one.
const fn shape(c: char) -> Option<[&'static str; 4]> {
    Some(match c {
        '0' => ["🭉🭂🬎🭍🬾", "🭅▌ ▐▌", "🭖▌ ▐▌", "🭤🭓🬹🭞🭙"],
        '1' => [" 🭆🭂▌ ", " 🭘▐▌ ", "  ▐▌ ", "  ▐▌ "],
        '2' => ["🭉🭂🬎🭍🬾", "🭢🭘🭇🭃🭛", " 🭊🬜🭚 ", "🬇🭓🬺🬹🬓"],
        '3' => ["🭉🭂🬎🭍🬾", "🭢🭘🬭🭃🭛", "🭇🬽🭣🬨🬓", "🭤🭓🬹🭞🬄"],
        '4' => [" 🭇🭄🭍 ", "🭇🭃🭚█ ", "▐🬲🭆█🬿", "🭢🬂🬂🭓🭘"],
        '5' => ["🭋🭝🬎🬌 ", "▐🬲🭆🭑🬼", "🬠🬐 🭖▌", "🬉🬪🬹🭞🭙"],
        '6' => ["🭉🭂🬎🭍🬾", "🭅🬲🭆🭑🬼", "🭖🬕🭗🭖▌", "🭤🭓🬹🭞🭙"],
        '7' => ["🬇🬍🬎🭍🬓", "  🭋🭟🭗", " 🭇🭃🭛 ", " 🬉🭚  "],
        '8' => ["🬦🬜🬎🭍🬾", "🬉🭎🬭🬝🭙", "🭄🬕🬂🭔🬓", "🭥🬪🬹🭞🭙"],
        '9' => ["🭉🭂🬎🭍🬾", "▐🭐🭇🬷🭐", "🭢🭧🭜🬨🭡", "🭤🭓🬹🭞🭙"],
        ',' => [" ", " ", "🭑", "🭡"],
        _ => return None,
    })
}

/// Columns of a character's rows.
fn columns(rows: &[&str; 4]) -> u16 {
    rows.first().map_or(0, |row| {
        u16::try_from(row.chars().count()).unwrap_or(u16::MAX)
    })
}

/// A number drawn large: `text` holds digits and thousands commas.
pub struct BigNumber<'a> {
    /// The number as written, `2,214`.
    pub text: &'a str,
    /// Its style.
    pub style: Style,
}

impl BigNumber<'_> {
    /// Columns the number takes: each character's width, side by side.
    #[must_use]
    pub fn width(&self) -> u16 {
        self.text
            .chars()
            .filter_map(shape)
            .fold(0_u16, |sum, rows| sum.saturating_add(columns(&rows)))
    }
}

impl Widget for BigNumber<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        let mut x = area.x;
        for rows in self.text.chars().filter_map(shape) {
            if x >= area.right() {
                break;
            }
            let room = usize::from(area.right().saturating_sub(x));
            for (row, text) in (0_u16..area.height).zip(rows) {
                buf.set_stringn(x, area.y.saturating_add(row), text, room, self.style);
            }
            x = x.saturating_add(columns(&rows));
        }
    }
}
