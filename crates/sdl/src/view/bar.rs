//! The bar split by state (F1): parts, each a count with a colour, over a total; every non-zero
//! part gets at least one cell, the rest of the parts share by size, and what the parts do not
//! cover stays unfilled.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::widgets::Widget;

/// `part * cells / whole`, rounded down, and what was left over before the division.
fn share(part: u64, whole: u64, cells: usize) -> (usize, u128) {
    let numerator = u128::from(part).saturating_mul(u128::try_from(cells).unwrap_or(0));
    let whole = u128::from(whole).max(1);
    let floor = numerator.checked_div(whole).unwrap_or(0);
    let rest = numerator.checked_rem(whole).unwrap_or(0);
    (usize::try_from(floor).unwrap_or(usize::MAX), rest)
}

/// How many of `width` cells each part fills. The parts' cells never add up to more than `width`;
/// a bar whose parts fill `total` is full; a part of at least one song has at least one cell
/// (unless there are more parts than cells).
#[must_use]
pub fn cells(parts: &[u64], total: u64, width: usize) -> Vec<usize> {
    let mut out = vec![0_usize; parts.len()];
    let filled = parts
        .iter()
        .fold(0_u64, |sum, part| sum.saturating_add(*part));
    let total = total.max(filled);
    if filled == 0 || width == 0 {
        return out;
    }
    let nonzero = parts.iter().filter(|part| **part > 0).count();
    let (floor, rest) = share(filled, total, width);
    let rounded = floor.saturating_add(usize::from(rest.saturating_mul(2) >= u128::from(total)));
    // Parts that do not fill the total leave a cell unfilled, however nearly they do.
    let room = if filled < total {
        width.saturating_sub(1)
    } else {
        width
    };
    let target = rounded.min(room).max(nonzero).min(width);
    // The target shared by size: floors first, then one more to the largest remainders.
    let mut remainders: Vec<(usize, u128)> = Vec::new();
    for (at, part) in parts.iter().enumerate() {
        let (cells, rest) = share(*part, filled, target);
        if let Some(slot) = out.get_mut(at) {
            *slot = cells;
        }
        remainders.push((at, rest));
    }
    let given = out
        .iter()
        .fold(0_usize, |sum, cells| sum.saturating_add(*cells));
    remainders.sort_by_key(|(_, rest)| std::cmp::Reverse(*rest));
    for (at, _) in remainders.into_iter().take(target.saturating_sub(given)) {
        if let Some(slot) = out.get_mut(at) {
            *slot = slot.saturating_add(1);
        }
    }
    // A part that is not empty has a cell, taken from the largest part when the bar is spent.
    for (at, part) in parts.iter().enumerate() {
        if *part == 0 || out.get(at).is_none_or(|cells| *cells > 0) {
            continue;
        }
        let spent = out
            .iter()
            .fold(0_usize, |sum, cells| sum.saturating_add(*cells));
        let largest = out
            .iter()
            .enumerate()
            .max_by_key(|(_, cells)| **cells)
            .map(|(index, _)| index);
        let taken = spent >= target
            && largest
                .and_then(|index| out.get_mut(index))
                .filter(|cells| **cells > 1)
                .map(|cells| *cells = cells.saturating_sub(1))
                .is_some();
        if (taken || spent < target)
            && let Some(slot) = out.get_mut(at)
        {
            *slot = 1;
        }
    }
    out
}

/// The bar as a widget: one row, filled in each part's style, the rest unfilled.
#[derive(Debug, Clone)]
pub struct Bar {
    /// Each part's count and style.
    pub parts: Vec<(u64, Style)>,
    /// The whole the parts are of.
    pub total: u64,
    /// The unfilled cells' style.
    pub unfilled: Style,
}

impl Widget for Bar {
    fn render(self, area: Rect, buf: &mut Buffer) {
        let counts: Vec<u64> = self.parts.iter().map(|(count, _)| *count).collect();
        let widths = cells(&counts, self.total, usize::from(area.width));
        let mut x = area.x;
        for ((_, style), cells) in self.parts.iter().zip(widths) {
            for _ in 0..cells {
                if x < area.right()
                    && let Some(cell) = buf.cell_mut((x, area.y))
                {
                    cell.set_symbol("█").set_style(*style);
                }
                x = x.saturating_add(1);
            }
        }
        while x < area.right() {
            if let Some(cell) = buf.cell_mut((x, area.y)) {
                cell.set_symbol("░").set_style(self.unfilled);
            }
            x = x.saturating_add(1);
        }
    }
}
