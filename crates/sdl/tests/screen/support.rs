//! What the tests share: an app of a size, a frame drawn into the `TestBackend` as lines of text,
//! and a search in them.

use std::time::Instant;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::layout::Size;
use sdl::app::{App, Cmd, Msg};
use sdl::theme::Theme;
use sdl::view;
use sdl_core::State;

/// An app of `width` by `height` showing `state`.
pub fn app_with(width: u16, height: u16, state: State) -> App {
    let mut app = App::new(Size::new(width, height), false);
    let _ = app.update(Msg::State(Box::new(state)), Instant::now());
    app
}

/// Draw `app` at its size and read the frame as one string per row.
pub fn draw(app: &mut App) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    let size = app.size;
    let mut terminal = Terminal::new(TestBackend::new(size.width, size.height))?;
    terminal.draw(|frame| {
        let _ = view::draw(frame, app, Theme::new(false));
    })?;
    let buffer = terminal.backend().buffer();
    Ok((0..size.height)
        .map(|y| {
            (0..size.width)
                .filter_map(|x| buffer.cell((x, y)).map(|cell| cell.symbol().to_owned()))
                .collect::<String>()
                // Words that must stay together are joined with no-break spaces.
                .replace('\u{a0}', " ")
        })
        .collect())
}

/// Draw `app` with colours and return the buffer, to look at styles.
pub fn draw_coloured(app: &mut App) -> Result<Buffer, Box<dyn std::error::Error>> {
    let size = app.size;
    let mut terminal = Terminal::new(TestBackend::new(size.width, size.height))?;
    terminal.draw(|frame| {
        let _ = view::draw(frame, app, Theme::new(true));
    })?;
    Ok(terminal.backend().buffer().clone())
}

/// The columns (counted in characters) where `text` starts on `row`.
pub fn columns_of(lines: &[String], row: usize, text: &str) -> Vec<usize> {
    let Some(line) = lines.get(row) else {
        return Vec::new();
    };
    let chars: Vec<char> = line.chars().collect();
    let needle: Vec<char> = text.chars().collect();
    (0..chars.len())
        .filter(|at| chars.get(*at..at.saturating_add(needle.len())) == Some(needle.as_slice()))
        .collect()
}

/// The first row holding `text`.
pub fn row_of(lines: &[String], text: &str) -> Option<usize> {
    lines.iter().position(|line| line.contains(text))
}

/// A frame of the default state at `width` by `height`.
pub fn blank(width: u16, height: u16) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    draw(&mut app_with(width, height, State::default()))
}

/// Whether any row of the frame holds `text`.
pub fn shows(lines: &[String], text: &str) -> bool {
    lines.iter().any(|line| line.contains(text))
}

/// Press `code` and answer with the commands that come out.
pub fn press(app: &mut App, code: KeyCode) -> Vec<Cmd> {
    app.update(
        Msg::Key(KeyEvent::new(code, KeyModifiers::NONE)),
        Instant::now(),
    )
}
