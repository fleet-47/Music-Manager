//! The event loop (F2): it owns the terminal and the screen end of the pipeline handle. It draws
//! only after something changed: a key, mouse or paste event, a new state, a resize, or a timer
//! the app asked for. All queued changes are applied before one draw. With nothing running and no
//! effect playing the loop waits on input and the state alone, and no timer exists.

use std::io::stdout;
use std::time::{Duration, Instant};

use color_eyre::eyre::Result;
use crossterm::event::{
    DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture,
    Event as TermEvent, EventStream, KeyEventKind, MouseEventKind,
};
use crossterm::execute;
use futures::StreamExt;
use ratatui::DefaultTerminal;
use ratatui::layout::Size;
use sdl_core::{Command, ScreenHandle};
use tokio::signal::unix::{SignalKind, signal};

use crate::app::{App, Card, Cmd, MainTarget, Msg};
use crate::effects::{Effects, Scene};
use crate::theme::Theme;
use crate::view;
use crate::wake::next_wake;

/// Run the screen until the owner quits.
///
/// # Errors
/// The terminal could not be set up or drawn to.
pub async fn run(handle: ScreenHandle, animations: bool) -> Result<()> {
    // `try_init` can fail after raw mode is on, so the terminal is restored on every path.
    let result = match ratatui::try_init() {
        Ok(mut terminal) => {
            // After `try_init`, which installs the hook that leaves raw mode and the alternate
            // screen: this one, running first, gives back the mouse and paste modes too.
            release_input_on_panic();
            match execute!(stdout(), EnableBracketedPaste, EnableMouseCapture) {
                Ok(()) => event_loop(&mut terminal, handle, animations).await,
                Err(error) => Err(error.into()),
            }
        }
        Err(error) => Err(error.into()),
    };
    // Best effort: the terminal is being given back, and there is no better place to report this.
    let _ = execute!(stdout(), DisableMouseCapture, DisableBracketedPaste);
    ratatui::restore();
    result
}

/// A panic must not leave the terminal reporting every mouse move to the shell.
fn release_input_on_panic() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        // Best effort: the panic report is what matters now.
        let _ = execute!(stdout(), DisableMouseCapture, DisableBracketedPaste);
        previous(info);
    }));
}

/// Wait for `wake`, or forever when no timer is wanted.
async fn timer(wake: Option<Duration>) {
    match wake {
        Some(wake) => tokio::time::sleep(wake).await,
        None => std::future::pending().await,
    }
}

async fn event_loop(
    terminal: &mut DefaultTerminal,
    mut handle: ScreenHandle,
    animations: bool,
) -> Result<()> {
    let theme = Theme::from_env();
    let size = terminal.size()?;
    let mut app = App::new(
        Size::new(size.width, size.height),
        animations && theme.base().is_some(),
    );
    app.state = handle.state.borrow_and_update().clone();
    let mut effects = Effects::default();
    let mut input = EventStream::new();
    // The terminal closed or the process was told to end: the same path as quitting (F11).
    let mut hangup = signal(SignalKind::hangup())?;
    let mut terminate = signal(SignalKind::terminate())?;
    let mut last_frame = Instant::now();
    let mut dirty = true;

    loop {
        if dirty {
            let frame_start = Instant::now();
            // An effect that has just started has played for no time yet.
            let elapsed = if app.animating {
                frame_start.duration_since(last_frame)
            } else {
                Duration::ZERO
            };
            terminal.draw(|frame| {
                let top = view::draw(frame, &mut app, theme);
                let ended = ended_cards(&mut app);
                if app.animations
                    && let Some(base) = theme.base()
                {
                    let scene = Scene {
                        popups: app
                            .popups
                            .len()
                            .saturating_add(usize::from(app.notice().is_some())),
                        top,
                        ended,
                    };
                    effects.begin(&scene, base);
                }
                let area = frame.area();
                effects.process(elapsed, frame.buffer_mut(), area);
            })?;
            app.animating = app.animations && effects.is_running();
            last_frame = frame_start;
            dirty = false;
        }
        let msgs = tokio::select! {
            Some(Ok(event)) = input.next() => from_terminal(event).into_iter().collect(),
            Ok(()) = handle.state.changed() => {
                vec![Msg::State(Box::new(handle.state.borrow_and_update().clone()))]
            }
            Some(()) = hangup.recv() => {
                // The pipeline may already be gone; there is nothing else to do about it.
                let _ = handle.commands.send(Command::Quit);
                return Ok(());
            }
            Some(()) = terminate.recv() => {
                // The pipeline may already be gone; there is nothing else to do about it.
                let _ = handle.commands.send(Command::Quit);
                return Ok(());
            }
            () = timer(next_wake(&app)) => vec![Msg::Wake],
        };
        for msg in msgs {
            dirty = true;
            for cmd in app.update(msg, Instant::now()) {
                match cmd {
                    // The pipeline may already be gone; the screen is closing then.
                    Cmd::Send(command) => {
                        let _ = handle.commands.send(command);
                    }
                    // A browser that cannot be opened is not worth an error popup here.
                    Cmd::Open(url) => {
                        let _ = open::that_detached(url);
                    }
                }
            }
        }
        if app.quit {
            return Ok(());
        }
    }
}

/// The cards whose stage just stopped running, each with its place among the cards and the
/// rectangle the frame drew it in, for the effect that flashes it.
fn ended_cards(app: &mut App) -> Vec<(usize, ratatui::layout::Rect)> {
    let cards = [Card::Sources, Card::Library, Card::Destinations];
    app.take_ended()
        .into_iter()
        .filter_map(|card| {
            let at = cards.iter().position(|each| *each == card)?;
            let area = app.hits.main.area_of(&MainTarget::Card(card))?;
            Some((at, area))
        })
        .collect()
}

fn from_terminal(event: TermEvent) -> Option<Msg> {
    match event {
        TermEvent::Key(key) if key.kind != KeyEventKind::Release => Some(Msg::Key(key)),
        // Moves change nothing, and the terminal sends one for every cell the pointer crosses: a
        // redraw for each would break "draw only after something changed".
        TermEvent::Mouse(mouse) if mouse.kind != MouseEventKind::Moved => Some(Msg::Mouse(mouse)),
        TermEvent::Paste(text) => Some(Msg::Paste(text)),
        TermEvent::Resize(width, height) => Some(Msg::Resize(Size::new(width, height))),
        _ => None,
    }
}
