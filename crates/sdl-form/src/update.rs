//! What a key, a click or a paste does to an input, given the description.

use std::path::{Path, PathBuf};

use crossterm::event::{
    Event, KeyCode, KeyEvent, KeyEventKind, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui_explorer::{FileExplorerBuilder, Input as Browse};
use tui_input::InputRequest;
use tui_input::backend::crossterm::to_input_request;
use tui_scrollbar::ScrollCommand;

use crate::field::{Choice, Field, Kind};
use crate::input::Slot;
use crate::input::stops;
use crate::rows;
use crate::{Description, Focus, HitMap, Input, Key, LIST_ROWS, Target};

/// One event for [`update`].
#[derive(Debug, Clone, Copy)]
pub enum Action<'a> {
    /// A key press.
    Key(KeyEvent),
    /// A mouse event, with the places the last [`crate::render`] reported.
    Mouse(MouseEvent, &'a HitMap<Target>),
    /// Pasted text.
    Paste(&'a str),
}

/// What an event did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reaction {
    /// The form has no use for it and nothing changed; the app may use it.
    Ignored,
    /// Something changed only in what is drawn (focus, scroll, filter, an open dropdown).
    Handled,
    /// A field's value changed.
    Changed(Key),
    /// A row of a list field was activated (Enter or a click).
    Activated {
        /// The list field.
        field: Key,
        /// The row's option id.
        id: String,
    },
    /// Enter or the primary button, while the description says it may continue.
    Continue,
    /// Esc with nothing to clear, or the Cancel button.
    Cancel,
}

/// Apply `action` to `input`, as `description` says the form is now.
#[must_use]
pub fn update(description: &Description, input: &mut Input, action: Action<'_>) -> Reaction {
    input.reconcile(description);
    match action {
        Action::Key(key) => key_event(description, input, key),
        Action::Paste(text) => paste(description, input, text),
        Action::Mouse(event, hits) => mouse(description, input, event, hits),
    }
}

/// A key press (repeats count; releases are ignored).
fn key_event(description: &Description, input: &mut Input, event: KeyEvent) -> Reaction {
    if event.kind == KeyEventKind::Release {
        return Reaction::Ignored;
    }
    if input.browser.is_some() {
        return browser_key(input, event);
    }
    match event.code {
        KeyCode::Tab => walk(description, input, 1),
        KeyCode::BackTab => walk(description, input, -1),
        KeyCode::Esc => escape(description, input),
        KeyCode::Enter => enter(description, input),
        code => match input.focus(description) {
            Focus::Field(key) => field_key(description, input, key, event),
            _ => match code {
                KeyCode::Up => walk(description, input, -1),
                KeyCode::Down => walk(description, input, 1),
                _ => Reaction::Ignored,
            },
        },
    }
}

/// A key inside field `key`: on a single-row field Up and Down move to the previous or next
/// stop; typing goes into a text field.
fn field_key(description: &Description, input: &mut Input, key: Key, event: KeyEvent) -> Reaction {
    let step = match event.code {
        KeyCode::Up => Some(-1),
        KeyCode::Down => Some(1),
        _ => None,
    };
    let Some(field) = description.fields.iter().find(|field| field.key == key) else {
        return Reaction::Ignored;
    };
    match field.kind {
        Kind::Text | Kind::Folder => match step {
            Some(step) => walk(description, input, step),
            None => edit_text(&mut input.slot_mut(key).text, event, Reaction::Changed(key)),
        },
        Kind::Toggle => match (event.code, step) {
            (KeyCode::Char(' '), _) => {
                let slot = input.slot_mut(key);
                slot.flag = !slot.flag;
                Reaction::Changed(key)
            }
            (_, Some(step)) => walk(description, input, step),
            _ => Reaction::Ignored,
        },
        Kind::Dropdown => match (event.code, step) {
            (KeyCode::Char(' '), _) if input.open == Some(key) => choose_at_cursor(field, input),
            (KeyCode::Char(' '), _) => {
                open_dropdown(field, input);
                Reaction::Handled
            }
            (_, Some(step)) if input.open == Some(key) => {
                let last = field.options.len().saturating_sub(1);
                let slot = input.slot_mut(key);
                slot.cursor = slot.cursor.saturating_add_signed(step).min(last);
                Reaction::Handled
            }
            (_, Some(step)) => walk(description, input, step),
            _ => Reaction::Ignored,
        },
        Kind::Radio => match step {
            Some(step) if !field.options.is_empty() => {
                let last = field.options.len().saturating_sub(1);
                let slot = input.slot_mut(key);
                let at = slot
                    .chosen
                    .as_ref()
                    .and_then(|id| field.options.iter().position(|option| &option.id == id));
                // With nothing chosen yet, either arrow chooses the first option.
                let to = at.map_or(0, |at| at.saturating_add_signed(step).min(last));
                if at == Some(to) {
                    return Reaction::Handled;
                }
                slot.chosen = field.options.get(to).map(|option| option.id.clone());
                slot.cursor = to;
                Reaction::Changed(key)
            }
            Some(step) => walk(description, input, step),
            None => Reaction::Ignored,
        },
        Kind::Ticks if event.code == KeyCode::Char(' ') => tick_at_cursor(field, input),
        Kind::Ticks | Kind::List => list_key(field, input, event, step),
    }
}

fn open_dropdown(field: &Field, input: &mut Input) {
    input.open = Some(field.key);
    let slot = input.slot_mut(field.key);
    slot.cursor = slot
        .chosen
        .as_ref()
        .and_then(|id| field.options.iter().position(|option| &option.id == id))
        .unwrap_or(0);
}

fn choose_at_cursor(field: &Field, input: &mut Input) -> Reaction {
    input.open = None;
    let slot = input.slot_mut(field.key);
    match field.options.get(slot.cursor) {
        Some(option) => {
            slot.chosen = Some(option.id.clone());
            Reaction::Changed(field.key)
        }
        None => Reaction::Handled,
    }
}

/// The option under listed row `row`.
fn option_at<'a>(field: &'a Field, slot: &Slot, row: usize) -> Option<&'a Choice> {
    rows::listed(field, slot)
        .get(row)
        .and_then(|at| field.options.get(*at))
}

fn tick_at_cursor(field: &Field, input: &mut Input) -> Reaction {
    let slot = input.slot_mut(field.key);
    let Some(id) = option_at(field, slot, slot.cursor).map(|option| option.id.clone()) else {
        return Reaction::Handled;
    };
    if !slot.ticked.remove(&id) {
        slot.ticked.insert(id);
    }
    Reaction::Changed(field.key)
}

fn activate(field: &Field, slot: &Slot, row: usize) -> Reaction {
    match option_at(field, slot, row) {
        Some(option) => Reaction::Activated {
            field: field.key,
            id: option.id.clone(),
        },
        None => Reaction::Handled,
    }
}

/// Up, Down, paging and typing in a list: the filter is a text box, and typing in it returns
/// the highlight to the best match.
fn list_key(field: &Field, input: &mut Input, event: KeyEvent, step: Option<isize>) -> Reaction {
    let slot = input.slot_mut(field.key);
    let page = isize::try_from(LIST_ROWS).unwrap_or(6);
    match (event.code, step) {
        (_, Some(step)) => rows::step(field, slot, step),
        (KeyCode::PageUp, _) => rows::step(field, slot, page.saturating_neg()),
        (KeyCode::PageDown, _) => rows::step(field, slot, page),
        _ => {
            let before = slot.filter.value().to_owned();
            return match to_input_request(&Event::Key(event)) {
                Some(request) => {
                    slot.filter.handle(request);
                    if slot.filter.value() != before {
                        slot.cursor = 0;
                        slot.offset = 0;
                    }
                    Reaction::Handled
                }
                None => Reaction::Ignored,
            };
        }
    }
    Reaction::Handled
}

/// Apply an editing key to a text box; `changed` when it changed the text.
fn edit_text(text: &mut tui_input::Input, event: KeyEvent, changed: Reaction) -> Reaction {
    match to_input_request(&Event::Key(event)) {
        Some(request) => {
            let before = text.value().to_owned();
            text.handle(request);
            if text.value() == before {
                Reaction::Handled
            } else {
                changed
            }
        }
        None => Reaction::Ignored,
    }
}

/// Pasted text goes into the focused text field, on one line.
fn paste(description: &Description, input: &mut Input, text: &str) -> Reaction {
    let Focus::Field(key) = input.focus(description) else {
        return Reaction::Ignored;
    };
    if input.browser.is_some() {
        return Reaction::Ignored;
    }
    match kind_of(description, key) {
        Some(Kind::Text | Kind::Folder) => {
            for c in one_line(text).chars() {
                input.slot_mut(key).text.handle(InputRequest::InsertChar(c));
            }
            Reaction::Changed(key)
        }
        _ => Reaction::Ignored,
    }
}

/// Pasted text as one line. Line breaks and tabs between two pieces of text become one space, so
/// what was pasted on separate lines stays apart; those at either end, and every other control
/// character, are dropped.
fn one_line(text: &str) -> String {
    text.split(['\n', '\r', '\t'])
        .map(|piece| {
            piece
                .chars()
                .filter(|c| !c.is_control())
                .collect::<String>()
        })
        .filter(|piece| !piece.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Move focus `step` stops, wrapping.
fn walk(description: &Description, input: &mut Input, step: isize) -> Reaction {
    let stops = stops(description);
    let here = input.focus(description);
    let at = stops.iter().position(|stop| stop == &here).unwrap_or(0);
    let count = isize::try_from(stops.len()).unwrap_or(1).max(1);
    let to = isize::try_from(at)
        .unwrap_or(0)
        .saturating_add(step)
        .rem_euclid(count);
    input.open = None;
    if let Some(next) = usize::try_from(to).ok().and_then(|to| stops.get(to)) {
        input.focus = Some(next.clone());
    }
    Reaction::Handled
}

fn kind_of(description: &Description, key: Key) -> Option<Kind> {
    description
        .fields
        .iter()
        .find(|field| field.key == key)
        .map(|field| field.kind)
}

/// Esc clears a non-empty filter, otherwise cancels.
fn escape(description: &Description, input: &mut Input) -> Reaction {
    if let Focus::Field(key) = input.focus(description)
        && matches!(kind_of(description, key), Some(Kind::Ticks | Kind::List))
        && !input.filter(key).is_empty()
    {
        input.slot_mut(key).filter.reset();
        return Reaction::Handled;
    }
    if input.open.take().is_some() {
        return Reaction::Handled;
    }
    Reaction::Cancel
}

fn enter(description: &Description, input: &mut Input) -> Reaction {
    match input.focus(description) {
        Focus::Cancel => Reaction::Cancel,
        Focus::Browse(key) => open_browser(input, key),
        Focus::Field(key) if kind_of(description, key) == Some(Kind::Dropdown) => {
            match description.fields.iter().find(|field| field.key == key) {
                Some(field) if input.open == Some(key) => choose_at_cursor(field, input),
                Some(field) => {
                    open_dropdown(field, input);
                    Reaction::Handled
                }
                None => Reaction::Ignored,
            }
        }
        Focus::Field(key) if kind_of(description, key) == Some(Kind::List) => {
            let slot = input.slot(key);
            description
                .fields
                .iter()
                .find(|field| field.key == key)
                .map_or(Reaction::Ignored, |field| {
                    activate(field, &slot, slot.cursor)
                })
        }
        _ if description.can_continue => Reaction::Continue,
        _ => Reaction::Handled,
    }
}

fn open_browser(input: &mut Input, key: Key) -> Reaction {
    let start = browse_start(input.text(key));
    // Only folders are listed: the browser chooses a folder, so files would only be noise.
    let explorer = FileExplorerBuilder::default()
        .working_dir(start)
        .filter_map(|file| file.is_dir.then_some(file))
        .build();
    // A folder that cannot be listed leaves the field as it was; the text field still works.
    if let Ok(browser) = explorer {
        input.browser = Some((key, Box::new(browser)));
    }
    Reaction::Handled
}

fn browser_key(input: &mut Input, event: KeyEvent) -> Reaction {
    match event.code {
        KeyCode::Esc => close_browser(input, false),
        KeyCode::Enter => close_browser(input, true),
        _ => {
            let request = Browse::from(&Event::Key(event));
            let Some((_, browser)) = input.browser.as_mut() else {
                return Reaction::Ignored;
            };
            if request == Browse::None {
                return Reaction::Ignored;
            }
            // A folder that cannot be opened leaves the browser where it was.
            let _ = browser.handle(request);
            Reaction::Handled
        }
    }
}

/// Close the browser; with `choose`, the folder it shows becomes the field's text.
fn close_browser(input: &mut Input, choose: bool) -> Reaction {
    let Some((key, browser)) = input.browser.take() else {
        return Reaction::Ignored;
    };
    if choose {
        input.set_text(key, &browser.cwd().display().to_string());
        return Reaction::Changed(key);
    }
    Reaction::Handled
}

/// Where the folder browser opens: the field's folder, else its nearest existing parent, else
/// the home folder, else the root.
fn browse_start(text: &str) -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let typed = match (text.strip_prefix('~'), &home) {
        (Some(rest), Some(home)) => home.join(rest.trim_start_matches('/')),
        _ => PathBuf::from(text),
    };
    let mut candidate: Option<&Path> = (!text.trim().is_empty()).then_some(typed.as_path());
    while let Some(path) = candidate {
        if path.is_dir() {
            return path.to_path_buf();
        }
        candidate = path.parent();
    }
    home.unwrap_or_else(|| PathBuf::from("/"))
}

fn field_of(description: &Description, key: Key) -> Option<&Field> {
    description.fields.iter().find(|field| field.key == key)
}

/// A mouse event, tested against the rectangles the last render recorded. A left click focuses
/// or activates what is under it; the wheel scrolls the list under it; a drag on a scrollbar
/// moves its list.
fn mouse(
    description: &Description,
    input: &mut Input,
    event: MouseEvent,
    hits: &HitMap<Target>,
) -> Reaction {
    let target = hits.at(event.column, event.row).cloned();
    match event.kind {
        MouseEventKind::Down(MouseButton::Left) => match target {
            Some(target) => click(description, input, &target, event, hits),
            None => Reaction::Ignored,
        },
        MouseEventKind::ScrollUp => wheel(description, input, target.as_ref(), -1),
        MouseEventKind::ScrollDown => wheel(description, input, target.as_ref(), 1),
        MouseEventKind::Drag(MouseButton::Left) | MouseEventKind::Up(MouseButton::Left) => {
            drag(description, input, event, hits)
        }
        _ => Reaction::Ignored,
    }
}

fn click(
    description: &Description,
    input: &mut Input,
    target: &Target,
    event: MouseEvent,
    hits: &HitMap<Target>,
) -> Reaction {
    // A click anywhere but on an open dropdown closes it, as moving the keyboard away does.
    let own = match target {
        Target::Field(key) | Target::Row { field: key, .. } => Some(*key),
        _ => None,
    };
    if input.open != own {
        input.open = None;
    }
    match target.clone() {
        Target::Primary => {
            input.focus = Some(Focus::Primary);
            if description.can_continue {
                Reaction::Continue
            } else {
                Reaction::Handled
            }
        }
        Target::Cancel => Reaction::Cancel,
        Target::BrowserChoose => close_browser(input, true),
        Target::BrowserBack => close_browser(input, false),
        Target::BrowserRow(index) => click_browser_row(input, index),
        Target::Browse(key) => {
            input.focus = Some(Focus::Browse(key));
            open_browser(input, key)
        }
        Target::Filter(key) => {
            input.focus = Some(Focus::Field(key));
            Reaction::Handled
        }
        Target::Scrollbar(key) => {
            input.focus = Some(Focus::Field(key));
            drag(description, input, event, hits)
        }
        Target::Field(key) => {
            input.focus = Some(Focus::Field(key));
            let Some(field) = field_of(description, key) else {
                return Reaction::Ignored;
            };
            match field.kind {
                Kind::Toggle => {
                    let slot = input.slot_mut(key);
                    slot.flag = !slot.flag;
                    Reaction::Changed(key)
                }
                Kind::Dropdown => {
                    if input.open == Some(key) {
                        input.open = None;
                    } else {
                        open_dropdown(field, input);
                    }
                    Reaction::Handled
                }
                _ => Reaction::Handled,
            }
        }
        Target::Row { field: key, index } => {
            input.focus = Some(Focus::Field(key));
            let Some(field) = field_of(description, key) else {
                return Reaction::Ignored;
            };
            match field.kind {
                Kind::Dropdown => {
                    input.slot_mut(key).cursor = index;
                    choose_at_cursor(field, input)
                }
                Kind::Radio => {
                    let slot = input.slot_mut(key);
                    slot.cursor = index;
                    slot.chosen = field.options.get(index).map(|option| option.id.clone());
                    Reaction::Changed(key)
                }
                Kind::Ticks => {
                    input.slot_mut(key).cursor = index;
                    tick_at_cursor(field, input)
                }
                Kind::List => {
                    let slot = input.slot_mut(key);
                    slot.cursor = index;
                    activate(field, slot, index)
                }
                _ => Reaction::Handled,
            }
        }
    }
}

/// A click on a browser row selects it; a second click on the selected row opens it.
fn click_browser_row(input: &mut Input, index: usize) -> Reaction {
    let Some((_, browser)) = input.browser.as_mut() else {
        return Reaction::Ignored;
    };
    if browser.selected_idx() == index {
        let _ = browser.handle(Browse::Right);
        return Reaction::Handled;
    }
    browser.set_selected_idx(index);
    Reaction::Handled
}

fn wheel(
    description: &Description,
    input: &mut Input,
    target: Option<&Target>,
    delta: isize,
) -> Reaction {
    if let Some((_, browser)) = input.browser.as_mut() {
        let _ = browser.handle(if delta < 0 { Browse::Up } else { Browse::Down });
        return Reaction::Handled;
    }
    let key = match target {
        Some(
            Target::Field(key)
            | Target::Row { field: key, .. }
            | Target::Filter(key)
            | Target::Scrollbar(key),
        ) => Some(*key),
        _ => None,
    };
    if let Some(field) = key.and_then(|key| field_of(description, key)) {
        match field.kind {
            Kind::Ticks | Kind::List => {
                let slot = input.slot_mut(field.key);
                let most = rows::listed(field, slot)
                    .len()
                    .saturating_sub(usize::from(LIST_ROWS));
                slot.offset = slot.offset.saturating_add_signed(delta).min(most);
                return Reaction::Handled;
            }
            // An open dropdown's list scrolls under the wheel as Up and Down move it.
            Kind::Dropdown if input.open == Some(field.key) => {
                let last = field.options.len().saturating_sub(1);
                let slot = input.slot_mut(field.key);
                slot.cursor = slot.cursor.saturating_add_signed(delta).min(last);
                return Reaction::Handled;
            }
            _ => {}
        }
    }
    // Anywhere else on the form the wheel moves through it as Tab and Shift+Tab do, so the
    // drawn part follows the focus and a form taller than the popup can be read to its end.
    if target.is_none() {
        return Reaction::Ignored;
    }
    walk(description, input, delta)
}

/// Pointer press, drag or release on the focused list's scrollbar (`tui-scrollbar`).
fn drag(
    description: &Description,
    input: &mut Input,
    event: MouseEvent,
    hits: &HitMap<Target>,
) -> Reaction {
    let Focus::Field(key) = input.focus(description) else {
        return Reaction::Ignored;
    };
    let Some(area) = hits.area_of(&Target::Scrollbar(key)) else {
        return Reaction::Ignored;
    };
    let Some(field) = field_of(description, key) else {
        return Reaction::Ignored;
    };
    if !matches!(field.kind, Kind::Ticks | Kind::List) {
        return Reaction::Ignored;
    }
    let bar = rows::scrollbar(field, &input.slot(key));
    match bar.handle_mouse_event(area, event, &mut input.drag) {
        Some(ScrollCommand::SetOffset(offset)) => {
            input.slot_mut(key).offset = offset;
            Reaction::Handled
        }
        None => Reaction::Ignored,
    }
}
