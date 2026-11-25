//! The app's own state and what it turns input into. It keeps the latest [`State`] the pipeline
//! published and its own view state: what is chosen, which popups are open, each open form's
//! input. [`App::update`] is the one place a [`Msg`] changes anything; it answers with the
//! [`Cmd`]s to carry out.

use std::time::Instant;

use crossterm::event::{KeyCode, KeyEvent, MouseEvent};
use ratatui::layout::Size;
use sdl_core::{
    Command, DestinationId, ErrorInfo, InstallOutcome, LibraryId, SourceId, State, Tool,
};
use sdl_form::HitMap;

use crate::rate::Rate;

mod destinations;
mod forms;
mod keys;
mod library;
mod mouse;
mod popup;
mod review;
mod scroll;

pub use forms::describe;
pub use popup::{
    DestinationsPopup, EJECT_COUNTDOWN, EjectPopup, Popup, ReviewDetail, ReviewPopup, SourcesPopup,
};

/// The three stage cards, left to right.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Card {
    /// Everything that brings music in.
    Sources,
    /// The chosen library and its genres.
    Library,
    /// Players and folders that take music out.
    Destinations,
}

/// An input to the app.
#[derive(Debug, Clone)]
pub enum Msg {
    /// A key press (the loop drops releases).
    Key(KeyEvent),
    /// A mouse event, tested against the rectangles the last frame drew.
    Mouse(MouseEvent),
    /// Pasted text (bracketed paste).
    Paste(String),
    /// The terminal changed size.
    Resize(Size),
    /// The pipeline published a new state.
    State(Box<State>),
    /// A timer the app asked for fired.
    Wake,
}

/// Something the app asks the event loop to do, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cmd {
    /// Send this command to the pipeline.
    Send(Command),
    /// Open a link in the browser.
    Open(String),
}

/// What a click on the main screen means.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MainTarget {
    /// A card.
    Card(Card),
    /// A line of a card's list, counted from the first line of the whole list.
    Line(Card, usize),
}

/// What a click in a plain popup (a question, the attention list, help) means.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PopupTarget {
    /// Yes, Eject.
    Yes,
    /// No, Keep mounted.
    No,
    /// Close.
    Close,
    /// An item of a long list.
    Item(usize),
    /// The popup's scrollbar.
    Scrollbar,
}

/// Where a popup's frame has its top left corner, and which popup that is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Anchor {
    /// The popup's title: another popup in the same place in the stack starts centred.
    pub title: String,
    /// The frame's top left corner.
    pub at: ratatui::layout::Position,
}

/// The rectangles the last frame drew. Written by the screen after each draw, read by
/// [`App::update`] for mouse events.
#[derive(Debug, Clone, Default)]
pub struct Hits {
    /// The cards and their lines.
    pub main: HitMap<MainTarget>,
    /// The footer's keys, each with the key a click on it presses.
    pub footer: HitMap<KeyCode>,
    /// A plain popup's buttons, items and scrollbar.
    pub popup: HitMap<PopupTarget>,
    /// The open form's elements (`sdl_form::render`'s map), for the popup on top.
    pub form: HitMap<sdl_form::Target>,
    /// Where each open popup's frame was drawn, bottom first, so a popup keeps its place while it
    /// is open even when its content gets shorter.
    pub anchors: Vec<Anchor>,
}

/// What the app has asked for and not seen the end of.
#[derive(Debug, Clone, Copy, Default)]
pub struct Asked {
    /// A tools install has not ended yet.
    pub installing: bool,
    /// The eject offer the state still holds has been answered, so it is not asked again.
    pub eject_answered: bool,
}

/// The whole app state.
#[derive(Debug)]
pub struct App {
    /// The latest state the pipeline published.
    pub state: State,
    /// The terminal size at the last draw or resize.
    pub size: Size,
    /// Whether effects may play (config `animations`, and `NO_COLOR` unset).
    pub animations: bool,
    /// The time at the last message.
    pub now: Instant,
    /// The rate of each card's songs finished, in card order.
    pub rates: [Rate; 3],
    /// What the rates were last counted for: the library, and the destination line.
    observing: (LibraryId, Option<DestinationId>),
    /// Spinner step: advances once for each new song the genre stage takes in hand.
    pub spin: usize,
    /// Whether an effect is playing; written by the screen after each draw.
    pub animating: bool,
    /// The chosen card.
    pub chosen: Card,
    /// The source line the keyboard is on; `None` until it moves.
    pub source: Option<SourceId>,
    /// The destination line the keyboard is on; `None` until it moves.
    pub destination: Option<DestinationId>,
    /// Open popups; the last is on top.
    pub popups: Vec<Popup>,
    /// What the last frame drew.
    pub hits: Hits,
    /// What the app has asked for and not seen the end of.
    pub asked: Asked,
    /// The identity of the player an eject was asked for, until it is gone.
    pub ejecting: Option<String>,
    /// How many notices the state held when the owner closed the oldest, while it may still hold it.
    pub dismissed: Option<usize>,

    /// Set when the app should leave the loop.
    pub quit: bool,
}

impl App {
    /// A new app with nothing open, Sources chosen, and the default state.
    #[must_use]
    pub fn new(size: Size, animations: bool) -> Self {
        Self {
            state: State::default(),
            size,
            animations,
            now: Instant::now(),
            rates: [Rate::default(), Rate::default(), Rate::default()],
            observing: (LibraryId::Own, None),
            spin: 0,
            animating: false,
            chosen: Card::Sources,
            source: None,
            destination: None,
            popups: Vec::new(),
            hits: Hits::default(),
            asked: Asked::default(),
            ejecting: None,
            dismissed: None,
            quit: false,
        }
    }

    /// Apply one message, and answer with what to carry out.
    pub fn update(&mut self, msg: Msg, now: Instant) -> Vec<Cmd> {
        self.now = now;
        let mut commands = match msg {
            Msg::Resize(size) => {
                self.size = size;
                Vec::new()
            }
            Msg::State(state) => {
                if state.library.in_hand != self.state.library.in_hand {
                    self.spin = self.spin.wrapping_add(1);
                }
                if state.tools != self.state.tools {
                    self.asked.installing = false;
                }
                self.state = *state;
                self.settle_eject();
                if self
                    .dismissed
                    .is_some_and(|held| self.state.notices.len() < held)
                {
                    self.dismissed = None;
                }
                self.observe();
                self.sync_popups()
            }
            Msg::Key(key) => self.on_key(key),
            Msg::Paste(text) => self.on_paste(&text),
            Msg::Mouse(event) => self.on_mouse(event),
            Msg::Wake => {
                self.tick_forms();
                Vec::new()
            }
        };
        commands.extend(self.tick());
        commands
    }

    /// Fold the songs finished that the state shows into each card's rate.
    fn observe(&mut self) {
        let sources = self.state.sources.counts.downloaded;
        let library = self.state.library.genres.has;
        let line = self
            .destination_index()
            .and_then(|at| self.state.destinations.lines.get(at));
        let destination = line.map_or(0, |line| line.songs_there);
        let now_on = (
            self.state.chosen.clone(),
            line.map(|line| line.destination.id.clone()),
        );
        // A count that belongs to another library or line is not songs finished.
        if now_on.0 != self.observing.0 {
            self.rates.iter_mut().for_each(Rate::reset);
        } else if now_on.1 != self.observing.1
            && let Some(rate) = self.rates.get_mut(2)
        {
            rate.reset();
        }
        self.observing = now_on;
        for (rate, finished) in self.rates.iter_mut().zip([sources, library, destination]) {
            rate.observe(self.now, finished);
        }
    }

    /// The line of the Destinations card the keyboard is on: the one it moved to, else at start
    /// the plugged-in player, else the one last synced, else the first.
    #[must_use]
    pub fn destination_index(&self) -> Option<usize> {
        let lines = &self.state.destinations.lines;
        let moved = self
            .destination
            .as_ref()
            .and_then(|id| lines.iter().position(|line| line.destination.id == *id));
        moved
            .or_else(|| lines.iter().position(|line| line.plugged_in))
            .or_else(|| {
                lines
                    .iter()
                    .enumerate()
                    .filter_map(|(at, line)| line.last_sync.map(|synced| (synced, at)))
                    .max()
                    .map(|(_, at)| at)
            })
            .or_else(|| (!lines.is_empty()).then_some(0))
    }

    /// What the first rows of the home screen say about the tools (F13): the missing ones with
    /// the key that installs them, or how an install ended; `None` when all are found.
    #[must_use]
    pub fn tools_banner(&self) -> Option<String> {
        let tools = &self.state.tools;
        match &tools.install {
            Some(InstallOutcome::NotOnPathYet) => {
                return Some(
                    "Installed, but not on PATH yet. Start sdl again with mise run tui.".to_owned(),
                );
            }
            Some(InstallOutcome::Failed(said)) => return Some(said.clone()),
            None => {}
        }
        if tools.missing.is_empty() {
            return None;
        }
        let names: Vec<&str> = tools
            .missing
            .iter()
            .map(|tool| match tool {
                Tool::YtDlp => "yt-dlp",
                Tool::Ffmpeg => "ffmpeg",
                Tool::Deno => "deno",
            })
            .collect();
        Some(format!(
            "{} not found on PATH. Press i to install with mise.",
            names.join(", ")
        ))
    }

    /// What would have to be waited for if the app quit now: a sync out, an eject, a tools
    /// install.
    #[must_use]
    pub fn running(&self) -> Vec<&'static str> {
        let mut running = Vec::new();
        if self.state.destinations.sync_out_running {
            running.push("a sync out");
        }
        if self.ejecting.is_some() {
            running.push("an eject");
        }
        if self.asked.installing {
            running.push("a tools install");
        }
        running
    }

    /// An eject ends when the player is gone, or something went wrong.
    fn settle_eject(&mut self) {
        let Some(id) = &self.ejecting else {
            return;
        };
        let there = self
            .state
            .players
            .iter()
            .any(|player| player.id() == id && player.not_mounted.is_none());
        if !there || !self.state.notices.is_empty() {
            self.ejecting = None;
        }
    }

    /// The notice shown now: the oldest the state holds, unless the owner has closed it.
    #[must_use]
    pub fn notice(&self) -> Option<&ErrorInfo> {
        self.state
            .notices
            .first()
            .filter(|_| self.dismissed.is_none())
    }

    /// The popup on top.
    #[must_use]
    pub fn top(&self) -> Option<&Popup> {
        self.popups.last()
    }
}
