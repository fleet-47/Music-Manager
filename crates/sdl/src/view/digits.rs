//! The large total (F1): digits three rows tall, drawn with heavy box-drawing lines, which every
//! terminal font has. A small widget of our own, like the bar: a pixel font drawn with block
//! quarters looks coarse at this size.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::widgets::Widget;

/// Rows a large number takes.
pub const ROWS: u16 = 3;

/// The three rows of a character; digits are three columns wide, the comma one.
const fn shape(c: char) -> Option<[&'static str; 3]> {
    Some(match c {
        '0' => ["┏━┓", "┃ ┃", "┗━┛"],
        '1' => ["╺┓ ", " ┃ ", "╺┻╸"],
        '2' => ["╺━┓", "┏━┛", "┗━╸"],
        '3' => ["╺━┓", "╺━┫", "╺━┛"],
        '4' => ["╻ ╻", "┗━┫", "  ╹"],
        '5' => ["┏━╸", "┗━┓", "╺━┛"],
        '6' => ["┏━╸", "┣━┓", "┗━┛"],
        '7' => ["╺━┓", "  ┃", "  ╹"],
        '8' => ["┏━┓", "┣━┫", "┗━┛"],
        '9' => ["┏━┓", "┗━┫", "╺━┛"],
        ',' => [" ", " ", "╻"],
        _ => return None,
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
    /// Columns the number takes: each character's width and one column between characters.
    #[must_use]
    pub fn width(&self) -> u16 {
        let mut columns = 0_u16;
        for (at, c) in self.text.chars().filter_map(shape).enumerate() {
            if at > 0 {
                columns = columns.saturating_add(1);
            }
            let wide = c[0].chars().count();
            columns = columns.saturating_add(u16::try_from(wide).unwrap_or(u16::MAX));
        }
        columns
    }
}

impl Widget for BigNumber<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        let mut x = area.x;
        for c in self.text.chars().filter_map(shape) {
            let mut wide = 0_u16;
            for (row, text) in (0_u16..).zip(c) {
                if row >= area.height {
                    break;
                }
                let room = usize::from(area.right().saturating_sub(x));
                buf.set_stringn(x, area.y.saturating_add(row), text, room, self.style);
                wide = u16::try_from(text.chars().count()).unwrap_or(u16::MAX);
            }
            x = x.saturating_add(wide).saturating_add(1);
            if x >= area.right() {
                break;
            }
        }
    }
}
