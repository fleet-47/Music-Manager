//! Mouse routing. A click on a footer key presses that key; the top of the screen takes the rest:
//! a notice, a popup, or the main screen. Each tests the position against the rectangles the last
//! frame recorded ([`super::Hits`]). Every mouse action has a key.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use sdl_form::Action;
use tui_scrollbar::{ScrollBar, ScrollBarInteraction, ScrollCommand, ScrollLengths};

use super::popup::Popup;
use super::scroll::Scroll;
use super::{App, Card, Cmd, MainTarget, PopupTarget};

fn pressed(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

impl App {
    /// A mouse event; only the left button and the wheel mean anything.
    pub(super) fn on_mouse(&mut self, event: MouseEvent) -> Vec<Cmd> {
        let down = event.kind == MouseEventKind::Down(MouseButton::Left);
        // A footer key is a button for its key, whatever is on top.
        if down && let Some(code) = self.hits.footer.at(event.column, event.row).copied() {
            return self.on_key(pressed(code));
        }
        if self.notice().is_some() {
            return self.on_plain_mouse(event);
        }
        match self.popups.pop() {
            Some(popup) => self.on_popup_mouse(popup, event),
            None => self.on_main_mouse(event),
        }
    }

    /// A mouse event for the popup on top, which is off the stack.
    fn on_popup_mouse(&mut self, popup: Popup, event: MouseEvent) -> Vec<Cmd> {
        let is_form = matches!(
            popup,
            Popup::Sources(_)
                | Popup::Paste(_)
                | Popup::Review(_)
                | Popup::Library(_)
                | Popup::Destinations(_)
        );
        if is_form {
            let hits = self.hits.form.clone();
            return self.feed(popup, Action::Mouse(event, &hits));
        }
        self.popups.push(popup);
        self.on_plain_mouse(event)
    }

    /// A click on a button, an item or the scrollbar of a plain popup; the wheel scrolls it.
    fn on_plain_mouse(&mut self, event: MouseEvent) -> Vec<Cmd> {
        let target = self.hits.popup.at(event.column, event.row).copied();
        match event.kind {
            MouseEventKind::Down(MouseButton::Left) => match target {
                Some(PopupTarget::Yes) => self.on_key(pressed(KeyCode::Char('y'))),
                Some(PopupTarget::No) => self.on_key(pressed(KeyCode::Char('n'))),
                Some(PopupTarget::Close) => self.on_key(pressed(KeyCode::Esc)),
                Some(PopupTarget::Item(index)) => {
                    let first = self
                        .scrolled()
                        .and_then(|(extent, _)| extent.items.get(index).map(|(start, _)| *start));
                    if let Some(line) = first {
                        self.scroll(Scroll::To(line));
                    }
                    Vec::new()
                }
                Some(PopupTarget::Scrollbar) => {
                    self.drag_scrollbar(event);
                    Vec::new()
                }
                None => Vec::new(),
            },
            MouseEventKind::Drag(MouseButton::Left) if target == Some(PopupTarget::Scrollbar) => {
                self.drag_scrollbar(event);
                Vec::new()
            }
            MouseEventKind::ScrollUp => {
                self.scroll(Scroll::By(-1));
                Vec::new()
            }
            MouseEventKind::ScrollDown => {
                self.scroll(Scroll::By(1));
                Vec::new()
            }
            _ => Vec::new(),
        }
    }

    /// Click or drag on the scrollbar: the thumb goes where the pointer is. A drag is read as a
    /// press at each new position, so no state has to outlive the event.
    fn drag_scrollbar(&mut self, event: MouseEvent) {
        let (Some((extent, at)), Some(area)) = (
            self.scrolled(),
            self.hits.popup.area_of(&PopupTarget::Scrollbar),
        ) else {
            return;
        };
        let bar = ScrollBar::vertical(ScrollLengths {
            content_len: extent.content,
            viewport_len: extent.viewport,
        })
        .offset(at);
        let press = MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            ..event
        };
        let mut fresh = ScrollBarInteraction::new();
        if let Some(ScrollCommand::SetOffset(line)) =
            bar.handle_mouse_event(area, press, &mut fresh)
        {
            self.scroll(Scroll::To(line));
        }
    }

    /// A click on a card chooses it, on a line chooses that line; the wheel moves along the list
    /// under it.
    fn on_main_mouse(&mut self, event: MouseEvent) -> Vec<Cmd> {
        let target = self.hits.main.at(event.column, event.row).copied();
        match (event.kind, target) {
            (MouseEventKind::Down(MouseButton::Left), Some(MainTarget::Card(card))) => {
                self.chosen = card;
            }
            (MouseEventKind::Down(MouseButton::Left), Some(MainTarget::Line(card, at))) => {
                self.chosen = card;
                self.choose_line(card, at);
            }
            (MouseEventKind::ScrollUp | MouseEventKind::ScrollDown, Some(target)) => {
                let card = match target {
                    MainTarget::Card(card) | MainTarget::Line(card, _) => card,
                };
                self.chosen = card;
                self.walk_lines(event.kind == MouseEventKind::ScrollDown);
            }
            _ => {}
        }
        Vec::new()
    }

    /// Put the keyboard on line `at` of `card`.
    fn choose_line(&mut self, card: Card, at: usize) {
        match card {
            Card::Sources => {
                self.source = self.state.sources.lines.get(at).map(|line| line.id.clone());
            }
            Card::Destinations => {
                self.destination = self
                    .state
                    .destinations
                    .lines
                    .get(at)
                    .map(|line| line.destination.id.clone());
            }
            Card::Library => {}
        }
    }
}
