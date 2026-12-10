//! The form kit: one shared form for every function of the app (modelled on Charm's Huh). It
//! knows nothing about the app.
//!
//! A form is two things. A [`Description`] says what the form is right now and is built afresh
//! from the app's state each time. An [`Input`] is all the form keeps: what was typed and ticked,
//! the focus, a filter's text, an open dropdown. The kit has two calls:
//!
//! ```text
//! draw:    let hits = render(&description, &input, area, buf, &style);   size(&description, &input, max)
//! feed:    let reaction = update(&description, &mut input, Action::Key(key));
//!          // Action::Mouse(event, &hits) with the places the last render reported; Action::Paste(text)
//! read:    input.text(key), input.chosen(key), input.ticked(key), input.flag(key)
//! ```
//!
//! Fixed heights: a list shows [`LIST_ROWS`] rows (or the rows its description gives) and scrolls
//! inside them; an open dropdown shows at most eight. So [`size`] and [`render`] are functions of the description and input alone.

mod draw;
mod field;
mod filter;
mod hits;
mod input;
mod rows;
mod update;

pub use draw::{FormStyle, fit_lists, render, size};
pub use field::{Choice, Description, Field, Key, Part};
pub use hits::{HitMap, Target};
pub use input::{Focus, Input};
pub use update::{Action, Reaction, update};

/// Rows a tick list or list shows at once; longer lists scroll inside them.
pub const LIST_ROWS: u16 = 6;

/// One frame of the spinner, for a step counter that only ever goes up: the app's spinner step
/// and a form's ([`Input::tick`]) both go through here, so every spinner on screen looks the same.
#[must_use]
pub fn spinner(step: usize) -> &'static str {
    let frames = throbber_widgets_tui::BRAILLE_DOUBLE.symbols;
    step.checked_rem(frames.len())
        .and_then(|at| frames.get(at))
        .copied()
        .unwrap_or("")
}
