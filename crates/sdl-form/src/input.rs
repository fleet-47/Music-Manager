//! The input: all a form keeps. What was typed and ticked, the focus, a filter's text, an open
//! dropdown, a scroll position, an open folder browser.

use std::collections::{BTreeMap, BTreeSet};

use ratatui_explorer::FileExplorer;
use tui_scrollbar::ScrollBarInteraction;

use crate::field::Kind;
use crate::{Description, Key, rows};

/// Where the keyboard is. Tab and Shift+Tab walk the fields in order, a folder field's Browse
/// action right after it, then the primary button, then Cancel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Focus {
    /// A field.
    Field(Key),
    /// The Browse action of a folder field.
    Browse(Key),
    /// The primary button.
    Primary,
    /// The Cancel button.
    Cancel,
}

/// What the user did to one field.
#[derive(Debug, Clone, Default)]
pub(crate) struct Slot {
    /// A text or folder field's text.
    pub(crate) text: tui_input::Input,
    /// A list's filter box.
    pub(crate) filter: tui_input::Input,
    /// The highlighted row among the listed rows.
    pub(crate) cursor: usize,
    /// A list's first row shown.
    pub(crate) offset: usize,
    /// A dropdown's or radio group's chosen option id.
    pub(crate) chosen: Option<String>,
    /// A tick list's ticked option ids.
    pub(crate) ticked: BTreeSet<String>,
    /// A toggle's state.
    pub(crate) flag: bool,
}

/// All a form keeps between renders. Make one with [`Input::new`], pre-fill it with the setters,
/// feed it through [`crate::update`], and read what the user chose with the getters.
#[derive(Debug, Default)]
pub struct Input {
    pub(crate) focus: Option<Focus>,
    pub(crate) slots: BTreeMap<Key, Slot>,
    pub(crate) open: Option<Key>,
    pub(crate) browser: Option<(Key, Box<FileExplorer>)>,
    pub(crate) drag: ScrollBarInteraction,
    pub(crate) spin: usize,
}

impl Input {
    /// An empty input, focused on the first stop of whatever description it meets.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The text box of field `key`; an empty one when the user has not touched it.
    pub(crate) fn slot_text(&self, key: Key) -> std::borrow::Cow<'_, tui_input::Input> {
        self.slots.get(key).map_or_else(
            || std::borrow::Cow::Owned(tui_input::Input::default()),
            |slot| std::borrow::Cow::Borrowed(&slot.text),
        )
    }

    /// The state of field `key`; an untouched one when the user has not touched it.
    pub(crate) fn slot(&self, key: Key) -> std::borrow::Cow<'_, Slot> {
        self.slots.get(key).map_or_else(
            || std::borrow::Cow::Owned(Slot::default()),
            std::borrow::Cow::Borrowed,
        )
    }

    pub(crate) fn slot_mut(&mut self, key: Key) -> &mut Slot {
        self.slots.entry(key).or_default()
    }

    /// What was typed in text or folder field `key`.
    #[must_use]
    pub fn text(&self, key: Key) -> &str {
        self.slots.get(key).map_or("", |slot| slot.text.value())
    }

    /// The id chosen in dropdown or radio group `key`.
    #[must_use]
    pub fn chosen(&self, key: Key) -> Option<&str> {
        self.slots.get(key)?.chosen.as_deref()
    }

    /// The ids ticked in tick list `key`, in id order.
    #[must_use]
    pub fn ticked(&self, key: Key) -> Vec<&str> {
        self.slots
            .get(key)
            .map(|slot| slot.ticked.iter().map(String::as_str).collect())
            .unwrap_or_default()
    }

    /// Whether toggle `key` is on.
    #[must_use]
    pub fn flag(&self, key: Key) -> bool {
        self.slots.get(key).is_some_and(|slot| slot.flag)
    }

    /// Put `text` in text or folder field `key` (pre-filling from what was remembered).
    pub fn set_text(&mut self, key: Key, text: &str) {
        self.slot_mut(key).text = tui_input::Input::new(text.to_owned());
    }

    /// Choose option `id` in dropdown or radio group `key`.
    pub fn set_chosen(&mut self, key: Key, id: &str) {
        self.slot_mut(key).chosen = Some(id.to_owned());
    }

    /// Tick exactly the options `ids` in tick list `key`.
    pub fn set_ticked(&mut self, key: Key, ids: &[&str]) {
        self.slot_mut(key).ticked = ids.iter().map(|id| (*id).to_owned()).collect();
    }

    /// Switch toggle `key`.
    pub fn set_flag(&mut self, key: Key, on: bool) {
        self.slot_mut(key).flag = on;
    }

    /// What was typed in the filter box of list `key`.
    #[must_use]
    pub fn filter(&self, key: Key) -> &str {
        self.slots.get(key).map_or("", |slot| slot.filter.value())
    }

    /// Put `text` in the filter box of list `key`.
    pub fn set_filter(&mut self, key: Key, text: &str) {
        self.slot_mut(key).filter = tui_input::Input::new(text.to_owned());
    }

    /// Where the keyboard is, for `description`: the first stop until the input moves it, and
    /// the first stop again when the field it was on is no longer described.
    #[must_use]
    pub fn focus(&self, description: &Description) -> Focus {
        let stops = stops(description);
        match &self.focus {
            Some(focus) if stops.contains(focus) => focus.clone(),
            _ => stops.into_iter().next().unwrap_or(Focus::Primary),
        }
    }

    /// Bring the input in line with `description`: a choice or a tick for an option that is no
    /// longer offered is dropped, and a highlight past the last row comes back to it.
    /// [`crate::update`] does this before every event.
    pub fn reconcile(&mut self, description: &Description) {
        for field in &description.fields {
            let Some(slot) = self.slots.get_mut(field.key) else {
                continue;
            };
            let offered = |id: &str| field.options.iter().any(|option| option.id == id);
            if slot.chosen.as_deref().is_some_and(|id| !offered(id)) {
                slot.chosen = None;
            }
            slot.ticked.retain(|id| offered(id));
            if matches!(field.kind, Kind::Ticks | Kind::List) {
                let last = rows::listed(field, slot).len().saturating_sub(1);
                slot.cursor = slot.cursor.min(last);
                slot.offset = slot.offset.min(slot.cursor);
            }
        }
    }

    /// Move the keyboard to `focus`.
    pub fn set_focus(&mut self, focus: Focus) {
        self.focus = Some(focus);
    }

    /// Advance the busy line's spinner one step; the screen calls it on each spinner wake.
    pub fn tick(&mut self) {
        self.spin = self.spin.wrapping_add(1);
    }
}

/// Every stop of the focus order for `description`.
pub(crate) fn stops(description: &Description) -> Vec<Focus> {
    let mut stops = Vec::new();
    for field in &description.fields {
        stops.push(Focus::Field(field.key));
        if field.kind == Kind::Folder {
            stops.push(Focus::Browse(field.key));
        }
    }
    stops.push(Focus::Primary);
    stops.push(Focus::Cancel);
    stops
}
