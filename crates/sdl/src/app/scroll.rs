//! Scrolling the long popups (the attention list, help): keys and the same numbers the drawing
//! uses, so a scroll never runs past the content.

use crossterm::event::{KeyCode, KeyEvent};
use ratatui::layout::Size;

use super::App;
use super::popup::Popup;
use crate::view::popups::{Extent, extent};

/// Where a scroll key or click moves the list.
#[derive(Debug, Clone, Copy)]
pub(super) enum Scroll {
    /// Up or down by this many lines.
    By(isize),
    /// A page up or down.
    Page(isize),
    /// To this wrapped line.
    To(usize),
    /// To the end.
    End,
}

fn step(at: usize, by: usize, up: bool) -> usize {
    if up {
        at.saturating_sub(by)
    } else {
        at.saturating_add(by)
    }
}

impl App {
    /// The extent of the scrolling popup on top, with its first line shown.
    pub(super) fn scrolled(&self) -> Option<(Extent, usize)> {
        let top = self.popups.last()?;
        let at = match top {
            Popup::Attention { scroll, .. } | Popup::Help { scroll } => *scroll,
            _ => return None,
        };
        let size = Size::new(self.size.width, self.size.height);
        extent(&self.state, top, size).map(|extent| (extent, at))
    }

    /// Move the scrolling popup on top; never past its content.
    pub(super) fn scroll(&mut self, to: Scroll) {
        let Some((extent, at)) = self.scrolled() else {
            return;
        };
        let max = extent.max_scroll();
        let page = extent.viewport.saturating_sub(1).max(1);
        let at = at.min(max);
        let next = match to {
            Scroll::By(n) => step(at, n.unsigned_abs(), n < 0),
            Scroll::Page(n) => step(at, page, n < 0),
            Scroll::To(line) => line,
            Scroll::End => max,
        }
        .min(max);
        if let Some(Popup::Attention { scroll, .. } | Popup::Help { scroll }) =
            self.popups.last_mut()
        {
            *scroll = next;
        }
    }

    /// Put the attention list's keyboard on song `item` (the last when past it), and scroll so
    /// the whole song shows.
    pub(super) fn attention_to(&mut self, item: usize) {
        let Some((extent, first)) = self.scrolled() else {
            return;
        };
        let item = item.min(extent.items.len().saturating_sub(1));
        let Some((start, len)) = extent.items.get(item).copied() else {
            return;
        };
        let end = start.saturating_add(len);
        let shown = if start < first {
            start
        } else if end > first.saturating_add(extent.viewport) {
            end.saturating_sub(extent.viewport).min(start)
        } else {
            first
        };
        if let Some(Popup::Attention { at, .. }) = self.popups.last_mut() {
            *at = item;
        }
        self.scroll(Scroll::To(shown));
    }

    /// A scroll key for the popup on top; `true` when it was one.
    pub(super) fn scroll_key(&mut self, key: KeyEvent) -> bool {
        match key.code {
            KeyCode::Up => self.scroll(Scroll::By(-1)),
            KeyCode::Down => self.scroll(Scroll::By(1)),
            KeyCode::PageUp => self.scroll(Scroll::Page(-1)),
            KeyCode::PageDown => self.scroll(Scroll::Page(1)),
            KeyCode::Home => self.scroll(Scroll::To(0)),
            KeyCode::End => self.scroll(Scroll::End),
            _ => return false,
        }
        true
    }
}
