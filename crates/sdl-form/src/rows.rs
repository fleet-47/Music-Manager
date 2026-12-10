//! The rows of a tick list or list: which options are listed after the filter, where the
//! highlight is, and the scrollbar.

use tui_scrollbar::{ScrollBar, ScrollLengths};

use crate::field::{Choice, Field};
use crate::filter::rank;
use crate::input::Slot;

/// Positions in `field.options` of the rows listed now: all of them, or those matching the
/// filter, best match first.
pub(crate) fn listed(field: &Field, slot: &Slot) -> Vec<usize> {
    let labels: Vec<String> = field.options.iter().map(Choice::label).collect();
    rank(&labels, slot.filter.value())
}

/// How many of the field's options are ticked.
pub(crate) fn ticked_count(field: &Field, slot: &Slot) -> usize {
    field
        .options
        .iter()
        .filter(|option| slot.ticked.contains(&option.id))
        .count()
}

/// Move the highlight by `delta` rows among the listed rows, staying inside them, and scroll so
/// it stays visible in the `rows` shown.
pub(crate) fn step(field: &Field, slot: &mut Slot, delta: isize, rows: u16) {
    let last = listed(field, slot).len().saturating_sub(1);
    slot.cursor = slot.cursor.saturating_add_signed(delta).min(last);
    reveal(slot, rows);
}

/// Scroll so the highlight is inside the `rows` shown.
pub(crate) fn reveal(slot: &mut Slot, rows: u16) {
    let rows = usize::from(rows);
    if slot.cursor < slot.offset {
        slot.offset = slot.cursor;
    } else if slot.cursor >= slot.offset.saturating_add(rows) {
        slot.offset = slot.cursor.saturating_add(1).saturating_sub(rows);
    }
}

/// The scrollbar of a list showing `rows` rows, from its state.
pub(crate) fn scrollbar(field: &Field, slot: &Slot, rows: u16) -> ScrollBar {
    ScrollBar::vertical(ScrollLengths {
        content_len: listed(field, slot).len(),
        viewport_len: usize::from(rows),
    })
    .offset(slot.offset)
}
