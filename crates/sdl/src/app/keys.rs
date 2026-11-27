//! Keys: on the main screen, choosing a card and a line and opening what the card opens; in a
//! popup, whatever the popup on top does with it.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use sdl_core::{Command, SignInState};
use sdl_form::{Action, Input, Reaction};

use super::forms;
use super::popup::{EjectPopup, Popup, SourcesPopup};
use super::{App, Card, Cmd};

/// The cards in the order Tab walks them.
const CARDS: [Card; 3] = [Card::Sources, Card::Library, Card::Destinations];

fn send(command: Command) -> Vec<Cmd> {
    vec![Cmd::Send(command)]
}

impl App {
    /// Move the chosen card `by` places along the cards, wrapping round.
    fn walk_cards(&mut self, by: usize) {
        let at = CARDS
            .iter()
            .position(|card| *card == self.chosen)
            .unwrap_or(0);
        let next = at.saturating_add(by).checked_rem(CARDS.len()).unwrap_or(0);
        self.chosen = CARDS.get(next).copied().unwrap_or(Card::Sources);
    }

    /// Move the keyboard `down` or up one line of the chosen card's list.
    pub(super) fn walk_lines(&mut self, down: bool) {
        match self.chosen {
            Card::Sources => {
                let lines = &self.state.sources.lines;
                let at = self
                    .source
                    .as_ref()
                    .and_then(|id| lines.iter().position(|line| line.id == *id));
                let next = step(at, down, lines.len());
                if let Some(line) = next.and_then(|at| lines.get(at)) {
                    self.source = Some(line.id.clone());
                }
            }
            Card::Destinations => {
                let lines = &self.state.destinations.lines;
                let next = step(self.destination_index(), down, lines.len());
                if let Some(line) = next.and_then(|at| lines.get(at)) {
                    self.destination = Some(line.destination.id.clone());
                }
            }
            Card::Library => {}
        }
    }

    /// A key: the popup on top takes it, else the main screen does.
    pub(super) fn on_key(&mut self, key: KeyEvent) -> Vec<Cmd> {
        if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
            return self.quit_or_ask();
        }
        // A notice is on top of everything.
        if self.notice().is_some() {
            if matches!(key.code, KeyCode::Esc | KeyCode::Enter | KeyCode::Char('q')) {
                let Some(id) = self.shown_notice().map(|notice| notice.id) else {
                    return Vec::new();
                };
                self.dismissed.push(id);
                return send(Command::DismissNotice(id));
            }
            return Vec::new();
        }
        match self.popups.pop() {
            Some(popup) => self.feed(popup, Action::Key(key)),
            None => self.on_main_key(key),
        }
    }

    /// Pasted text: the popup on top takes it; the main screen has no use for it.
    pub(super) fn on_paste(&mut self, text: &str) -> Vec<Cmd> {
        if self.notice().is_some() {
            return Vec::new();
        }
        match self.popups.pop() {
            Some(popup) => self.feed(popup, Action::Paste(text)),
            None => Vec::new(),
        }
    }

    /// A key on the main screen.
    fn on_main_key(&mut self, key: KeyEvent) -> Vec<Cmd> {
        match key.code {
            KeyCode::Right | KeyCode::Tab => self.walk_cards(1),
            KeyCode::Left | KeyCode::BackTab => self.walk_cards(CARDS.len().saturating_sub(1)),
            KeyCode::Down => self.walk_lines(true),
            KeyCode::Up => self.walk_lines(false),
            KeyCode::Enter => return self.open_chosen(),
            KeyCode::Char('p') => self.popups.push(Popup::Paste(Input::new())),
            KeyCode::Char('r') => return self.open_review(),
            KeyCode::Char('l') => self.open_libraries(),
            KeyCode::Char('?') => self.popups.push(Popup::Help { scroll: 0 }),
            KeyCode::Char('g') => return send(Command::AskGenresAgain),
            KeyCode::Char('a') => {
                self.popups.push(Popup::Attention { scroll: 0 });
                return send(Command::OpenAttention);
            }
            KeyCode::Char('s') => return self.stop_or_pause(),
            KeyCode::Char('i') if !self.state.tools.missing.is_empty() => {
                return send(Command::InstallTools);
            }
            KeyCode::Char('q') => return self.quit_or_ask(),
            KeyCode::Char('e') => self.ask_to_eject(),
            _ => {}
        }
        Vec::new()
    }

    /// `s`: pause or resume downloads on Sources, stop the sync out on Destinations.
    fn stop_or_pause(&self) -> Vec<Cmd> {
        match self.chosen {
            Card::Sources if self.state.sources.downloads_paused => send(Command::ResumeDownloads),
            Card::Sources => send(Command::PauseDownloads),
            Card::Destinations => send(Command::StopSyncOut),
            Card::Library => Vec::new(),
        }
    }

    /// The player the chosen destination is, when it is plugged in.
    fn chosen_player(&self) -> Option<&sdl_core::Device> {
        self.destination_index()
            .and_then(|at| self.state.destinations.lines.get(at))
            .filter(|line| line.plugged_in)
            .and_then(|line| {
                self.state
                    .players
                    .iter()
                    .find(|player| player.id() == line.destination.id.0)
            })
    }

    /// Whether the chosen destination is a plugged-in player, which `e` can eject.
    pub(crate) fn can_eject(&self) -> bool {
        self.chosen_player().is_some()
    }

    /// `e`: ask whether to eject the chosen destination, when it is a plugged-in player.
    fn ask_to_eject(&mut self) {
        let player = self.chosen_player().cloned();
        if let Some(device) = player {
            self.popups
                .push(Popup::Eject(EjectPopup::new(device, false)));
        }
    }

    /// A key for the attention list: scroll it, or close it.
    fn feed_attention(&mut self, popup: Popup, action: Action<'_>) -> Vec<Cmd> {
        self.popups.push(popup);
        let Action::Key(key) = action else {
            return Vec::new();
        };
        if self.scroll_key(key) {
            return Vec::new();
        }
        match key.code {
            KeyCode::Esc | KeyCode::Enter | KeyCode::Char('q') => {
                self.popups.pop();
                send(Command::CloseAttention)
            }
            _ => Vec::new(),
        }
    }

    /// Quit at once, or ask first while something must be waited for.
    fn quit_or_ask(&mut self) -> Vec<Cmd> {
        if self.running().is_empty() {
            self.quit = true;
            return send(Command::Quit);
        }
        if !matches!(self.popups.last(), Some(Popup::Quit { .. })) {
            self.popups.push(Popup::Quit { yes: false });
        }
        Vec::new()
    }

    /// A key for the question before quitting: `y` quits, `n` and Esc keep going, Enter presses
    /// the focused answer, and the other keys move the focus.
    fn feed_quit(&mut self, yes: bool, action: Action<'_>) -> Vec<Cmd> {
        let Action::Key(key) = action else {
            self.popups.push(Popup::Quit { yes });
            return Vec::new();
        };
        let answer = match key.code {
            KeyCode::Char('y' | 'Y') => Some(true),
            KeyCode::Char('n' | 'N') | KeyCode::Esc => Some(false),
            KeyCode::Enter => Some(yes),
            _ => None,
        };
        match answer {
            Some(true) => {
                self.quit = true;
                send(Command::Quit)
            }
            Some(false) => Vec::new(),
            None => {
                let moves = matches!(
                    key.code,
                    KeyCode::Left | KeyCode::Right | KeyCode::Tab | KeyCode::BackTab
                );
                self.popups.push(Popup::Quit { yes: yes != moves });
                Vec::new()
            }
        }
    }

    /// A key for help: scroll it, or close it.
    fn feed_help(&mut self, popup: Popup, action: Action<'_>) -> Vec<Cmd> {
        self.popups.push(popup);
        let Action::Key(key) = action else {
            return Vec::new();
        };
        if !self.scroll_key(key)
            && matches!(
                key.code,
                KeyCode::Esc | KeyCode::Enter | KeyCode::Char('q' | '?')
            )
        {
            self.popups.pop();
        }
        Vec::new()
    }

    /// A key for the eject question: `y` and Eject eject, `n`, Esc and Keep mounted keep it
    /// mounted; Enter presses the focused one, and the other keys move the focus.
    fn feed_eject(&mut self, mut question: EjectPopup, action: Action<'_>) -> Vec<Cmd> {
        let Action::Key(key) = action else {
            self.popups.push(Popup::Eject(question));
            return Vec::new();
        };
        let answer = match key.code {
            KeyCode::Char('y' | 'Y') => Some(true),
            KeyCode::Char('n' | 'N') | KeyCode::Esc => Some(false),
            KeyCode::Enter => Some(question.yes),
            KeyCode::Left | KeyCode::Right | KeyCode::Tab | KeyCode::BackTab => {
                question.yes = !question.yes;
                None
            }
            _ => None,
        };
        if let Some(yes) = answer {
            return self.answer_eject(question, yes);
        }
        self.popups.push(Popup::Eject(question));
        Vec::new()
    }

    /// The answer to the eject question: eject the player, or keep it mounted.
    fn answer_eject(&mut self, question: EjectPopup, yes: bool) -> Vec<Cmd> {
        self.asked.eject_answered = self.state.eject.is_some();
        if yes {
            send(Command::Eject(question.device))
        } else {
            send(Command::KeepMounted)
        }
    }

    /// A wake advances the busy spinner of the form on top.
    pub(super) fn tick_forms(&mut self) {
        match self.popups.last_mut() {
            Some(Popup::Sources(form)) => form.input.tick(),
            Some(Popup::Destinations(form)) => form.input.tick(),
            Some(Popup::Paste(input) | Popup::Library(input)) => input.tick(),
            Some(Popup::Review(review)) => match review.detail.as_mut() {
                Some(shown) => shown.input.tick(),
                None => review.list.tick(),
            },
            _ => {}
        }
    }

    /// What time brings: the eject question's countdown starts when it is on top and starts again
    /// when it is back on top; at zero it ejects.
    pub(super) fn tick(&mut self) -> Vec<Cmd> {
        let now = self.now;
        // A notice covers every popup.
        let top = self
            .popups
            .len()
            .checked_sub(1)
            .filter(|_| self.notice().is_none());
        for (at, popup) in self.popups.iter_mut().enumerate() {
            if let Popup::Eject(question) = popup {
                if Some(at) == top {
                    question.since.get_or_insert(now);
                } else {
                    question.since = None;
                }
            }
        }
        let expired = top.is_some()
            && matches!(
                self.popups.last(),
                Some(Popup::Eject(question)) if question.seconds_left(now) == 0
            );
        if expired && let Some(Popup::Eject(question)) = self.popups.pop() {
            return self.answer_eject(question, true);
        }
        Vec::new()
    }

    /// Enter: open what the chosen card opens.
    fn open_chosen(&mut self) -> Vec<Cmd> {
        match self.chosen {
            Card::Sources => {
                self.popups.push(Popup::Sources(SourcesPopup::default()));
                let mut commands = send(Command::OpenSources);
                commands.extend(self.sync_popups());
                commands
            }
            Card::Library => {
                self.open_libraries();
                Vec::new()
            }
            Card::Destinations => self.open_destinations(),
        }
    }

    /// Give `popup`, taken off the stack, one event; it goes back on the stack unless it closed.
    pub(super) fn feed(&mut self, popup: Popup, action: Action<'_>) -> Vec<Cmd> {
        match popup {
            Popup::Sources(form) => self.feed_sources(form, action),
            Popup::Paste(input) => self.feed_paste(input, action),
            Popup::Review(popup) => self.feed_review(popup, action),
            Popup::Library(input) => self.feed_library(input, action),
            Popup::Destinations(form) => self.feed_destinations(form, action),
            Popup::Attention { .. } => self.feed_attention(popup, action),
            Popup::Eject(question) => self.feed_eject(question, action),
            Popup::Quit { yes } => self.feed_quit(yes, action),
            Popup::Help { .. } => self.feed_help(popup, action),
        }
    }

    fn feed_paste(&mut self, mut input: Input, action: Action<'_>) -> Vec<Cmd> {
        let description = forms::paste(&input);
        match sdl_form::update(&description, &mut input, action) {
            Reaction::Continue => send(Command::AddLinks(forms::pasted(&input))),
            Reaction::Cancel => Vec::new(),
            _ => {
                self.popups.push(Popup::Paste(input));
                Vec::new()
            }
        }
    }

    fn feed_sources(&mut self, mut form: SourcesPopup, action: Action<'_>) -> Vec<Cmd> {
        form.prepare(&self.state);
        let description = forms::sources(&self.state, &form.input);
        let reaction = sdl_form::update(&description, &mut form.input, action);
        let step = self
            .state
            .sources_form
            .as_ref()
            .map(|shown| shown.sign_in.clone());
        let start = forms::start_sources(&self.state, &form.input);
        let (commands, keep) = match (reaction, step) {
            (Reaction::Continue, Some(SignInState::NeedsBrowser)) => {
                (send(Command::ContinueSignIn), true)
            }
            (Reaction::Continue, Some(SignInState::SignedIn)) => (send(start), false),
            (
                Reaction::Cancel,
                Some(SignInState::NeedsBrowser | SignInState::WaitingForBrowser),
            ) => (send(Command::CancelSignIn), true),
            (Reaction::Cancel, _) => (send(Command::CloseSources), false),
            (Reaction::Changed(field), Some(SignInState::SignedIn)) if field == forms::IMPORT => (
                send(Command::ChooseImportPlayer(
                    forms::import_player(&self.state, &form.input).cloned(),
                )),
                true,
            ),
            _ => (Vec::new(), true),
        };
        if keep {
            self.popups.push(Popup::Sources(form));
        }
        commands
    }

    /// Bring the popups in line with a new state: a form the state held and no longer holds is
    /// closed.
    pub(super) fn sync_popups(&mut self) -> Vec<Cmd> {
        let mut commands = Vec::new();
        let state = &self.state;
        let held = state.sources_form.is_some();
        let reviewing = matches!(state.songs_open, Some(sdl_core::SongList::Review(_)));
        let arranging = state.destinations_form.is_some();
        let offer = state.eject.clone();
        self.popups.retain_mut(|popup| match popup {
            Popup::Sources(form) => {
                form.seen |= held;
                form.prepare(state);
                !form.seen || held
            }
            Popup::Review(review) => {
                review.seen |= reviewing;
                !review.seen || reviewing
            }
            Popup::Destinations(form) => {
                form.seen |= arranging;
                if arranging && !form.shown {
                    form.shown = true;
                    commands.extend(Self::show_destination(state, &form.input));
                }
                !form.seen || arranging
            }
            Popup::Eject(question) => !question.offered || offer.is_some(),
            Popup::Paste(_)
            | Popup::Library(_)
            | Popup::Attention { .. }
            | Popup::Quit { .. }
            | Popup::Help { .. } => true,
        });
        match offer {
            None => self.asked.eject_answered = false,
            Some(device) => {
                let asked = self
                    .popups
                    .iter()
                    .any(|popup| matches!(popup, Popup::Eject(question) if question.offered));
                if !asked && !self.asked.eject_answered {
                    self.popups
                        .push(Popup::Eject(EjectPopup::new(device, true)));
                }
            }
        }
        commands
    }
}

/// The line after moving one `down` or up from `at` in a list of `len`; the first line when the
/// keyboard is on none yet.
fn step(at: Option<usize>, down: bool, len: usize) -> Option<usize> {
    let last = len.checked_sub(1)?;
    Some(match at {
        None => 0,
        Some(at) if down => at.saturating_add(1).min(last),
        Some(at) => at.saturating_sub(1),
    })
}
