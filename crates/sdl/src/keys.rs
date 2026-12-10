//! Every key, mouse action and glyph, once (F1): the footer shows the keys valid now, and help
//! lists them all, from this one place.

use crossterm::event::KeyCode;
use sdl_core::SourceKind;

use crate::app::{App, Card, Popup};
use crate::glyph;

/// One key shown in the footer: how it is written, what it does, and the key a click on it
/// presses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hint {
    /// The key as written.
    pub key: &'static str,
    /// What it does.
    pub words: &'static str,
    /// The key a click presses.
    pub code: KeyCode,
    /// Whether the footer keeps it when there is no room for all.
    pub essential: bool,
    /// Whether it only moves the keyboard: such keys are the first the footer drops.
    pub navigation: bool,
    /// Whether it acts on the chosen card or is needed now (pause, stop, eject, install, sync
    /// again): the footer drops such keys after the others.
    pub stage: bool,
}

const fn hint(key: &'static str, words: &'static str, code: KeyCode) -> Hint {
    Hint {
        key,
        words,
        code,
        essential: false,
        navigation: false,
        stage: false,
    }
}

const fn stage(key: &'static str, words: &'static str, code: KeyCode) -> Hint {
    Hint {
        key,
        words,
        code,
        essential: false,
        navigation: false,
        stage: true,
    }
}

const fn essential(key: &'static str, words: &'static str, code: KeyCode) -> Hint {
    Hint {
        key,
        words,
        code,
        essential: true,
        navigation: false,
        stage: false,
    }
}

const fn moving(key: &'static str, words: &'static str, code: KeyCode) -> Hint {
    Hint {
        key,
        words,
        code,
        essential: false,
        navigation: true,
        stage: false,
    }
}

impl App {
    /// The keys valid now, in the order the footer shows them.
    #[must_use]
    pub fn hints(&self) -> Vec<Hint> {
        if self.notice().is_some() {
            return vec![essential("Enter", "close", KeyCode::Enter)];
        }
        match self.popups.last() {
            Some(Popup::Quit { .. }) => vec![
                essential("y", "quit", KeyCode::Char('y')),
                essential("n", "keep going", KeyCode::Char('n')),
                moving("Tab", "move", KeyCode::Tab),
            ],
            Some(Popup::ApplyChoices { .. }) => vec![
                essential("y", "apply", KeyCode::Char('y')),
                essential("n", "discard", KeyCode::Char('n')),
                hint("Esc", "back", KeyCode::Esc),
            ],
            Some(Popup::Eject(_)) => vec![
                essential("y", "eject", KeyCode::Char('y')),
                essential("n", "keep mounted", KeyCode::Char('n')),
                moving("Tab", "move", KeyCode::Tab),
                hint("Enter", "answer", KeyCode::Enter),
            ],
            Some(Popup::Attention { .. }) => vec![
                moving("↑↓", "song", KeyCode::Down),
                hint("Enter", "review", KeyCode::Enter),
                essential("Esc", "close", KeyCode::Esc),
            ],
            Some(Popup::Help { .. }) => vec![
                moving("↑↓", "scroll", KeyCode::Down),
                essential("Esc", "close", KeyCode::Esc),
            ],
            Some(Popup::Review(review)) if review.detail.is_some() => vec![
                hint("1-5", "pick", KeyCode::Char('1')),
                hint("l", "later", KeyCode::Char('l')),
                hint("n", "never", KeyCode::Char('n')),
                hint("o", "open", KeyCode::Char('o')),
                moving("Tab", "next field", KeyCode::Tab),
                hint("Enter", "done", KeyCode::Enter),
                essential("Esc", "back", KeyCode::Esc),
            ],
            Some(Popup::Review(_)) => vec![
                moving("↑↓", "song", KeyCode::Down),
                hint("Enter", "open", KeyCode::Enter),
                moving("Tab", "next field", KeyCode::Tab),
                essential("Esc", "close", KeyCode::Esc),
            ],
            Some(Popup::Sources(_) | Popup::Destinations(_)) => vec![
                moving("Tab", "next field", KeyCode::Tab),
                hint("Space", "tick", KeyCode::Char(' ')),
                hint("Enter", "start", KeyCode::Enter),
                essential("Esc", "cancel", KeyCode::Esc),
            ],
            Some(_) => vec![
                moving("Tab", "next field", KeyCode::Tab),
                hint("Enter", "continue", KeyCode::Enter),
                essential("Esc", "cancel", KeyCode::Esc),
            ],
            None => self.main_hints(),
        }
    }

    fn main_hints(&self) -> Vec<Hint> {
        let state = &self.state;
        let enter = match self.chosen {
            Card::Sources => "sync",
            Card::Library => "choose",
            Card::Destinations => "send",
        };
        let mut hints = vec![
            moving("←→", "stage", KeyCode::Right),
            moving("↑↓", "line", KeyCode::Down),
            hint("Enter", enter, KeyCode::Enter),
            hint("p", "paste link", KeyCode::Char('p')),
            hint("r", "review", KeyCode::Char('r')),
            hint("l", "library", KeyCode::Char('l')),
        ];
        match self.chosen {
            Card::Sources if state.sources.downloads_paused => {
                hints.push(stage("s", "resume", KeyCode::Char('s')));
            }
            Card::Sources => hints.push(stage("s", "pause", KeyCode::Char('s'))),
            Card::Destinations if state.destinations.sync_out_running => {
                hints.push(stage("s", "stop", KeyCode::Char('s')));
            }
            Card::Library | Card::Destinations => {}
        }
        hints.push(hint("g", "genres", KeyCode::Char('g')));
        hints.push(hint("a", "attention", KeyCode::Char('a')));
        if self.can_eject() {
            hints.push(stage("e", "eject", KeyCode::Char('e')));
        }
        if self.chosen == Card::Sources && !state.sources.lines.is_empty() {
            hints.push(stage("u", "sync again", KeyCode::Char('u')));
        }
        if !state.tools.missing.is_empty() && !state.tools.installing {
            hints.push(stage("i", "install", KeyCode::Char('i')));
        }
        hints.push(essential("?", "help", KeyCode::Char('?')));
        hints.push(essential("q", "quit", KeyCode::Char('q')));
        hints
    }
}

/// A group of keys or glyphs in the help.
pub struct Section {
    /// The group's heading.
    pub title: &'static str,
    /// Each entry's key (or glyph) and what it does or means.
    pub entries: &'static [(&'static str, &'static str)],
    /// Whether the entries are glyphs, written `glyph meaning`, not in columns.
    pub glyphs: bool,
}

/// All the help says.
pub const HELP: &[Section] = &[
    Section {
        title: "Main screen",
        glyphs: false,
        entries: &[
            ("← → Tab", "choose a card"),
            ("↑ ↓", "choose a line in the card"),
            ("Enter", "open the card's form"),
            ("u", "sync the sources ticked before again"),
            ("p", "paste links"),
            ("r", "review held songs"),
            ("l", "choose the library"),
            ("s", "pause or resume downloads; stop the sync out"),
            ("g", "ask for genres again"),
            ("a", "list songs that need attention"),
            ("e", "eject the chosen player"),
            ("i", "install the missing tools"),
            ("?", "help"),
            ("q  Ctrl-C", "quit"),
        ],
    },
    Section {
        title: "Forms",
        glyphs: false,
        entries: &[
            ("Tab  Shift+Tab", "next, previous field"),
            ("↑ ↓", "move inside a field"),
            ("Space", "tick, or open a list"),
            ("Enter", "continue"),
            ("Esc", "clear a filter, or cancel"),
            ("o", "in Review, open the candidate in the browser"),
            (
                "1-5  l  n",
                "in a Review song, pick a candidate, later, never",
            ),
        ],
    },
    Section {
        title: "Questions and long lists",
        glyphs: false,
        entries: &[
            ("y  n", "answer a question"),
            ("Enter", "on a held song in the attention list, review it"),
            ("Tab  ← →", "move between the answers"),
            ("Enter", "press the focused answer, or close"),
            ("↑ ↓ PgUp PgDn", "scroll a long list"),
            ("Esc  q", "close"),
        ],
    },
    Section {
        title: "Mouse",
        glyphs: false,
        entries: &[
            ("click a card", "choose it"),
            ("click a line", "choose that line"),
            ("click a footer key", "press it"),
            ("click in a popup", "press a button, choose a row"),
            ("wheel", "scroll the list under it"),
        ],
    },
    Section {
        title: "Glyphs",
        glyphs: true,
        entries: &[
            (glyph::source(SourceKind::Liked), "Liked Songs"),
            (
                glyph::source(SourceKind::SpotifyPlaylist),
                "a Spotify playlist",
            ),
            (
                glyph::source(SourceKind::LinkPlaylist),
                "a saved link playlist",
            ),
            (glyph::source(SourceKind::SingleLinks), "single links"),
            (glyph::source(SourceKind::Player), "a player imported from"),
            (glyph::DONE, "done: downloaded, has its genre, or there"),
            (glyph::HELD, "held"),
            (glyph::FAILED, "failed"),
            (glyph::WAITING, "waiting: queued, for a genre, or to copy"),
            (glyph::NONE_FOUND, "no genre found"),
            (glyph::PLUGGED_IN, "a player that is plugged in"),
            (glyph::AWAY, "a player that is away"),
            (glyph::FOLDER, "a folder"),
            ("▰▱", "storage, used and free"),
            ("♪", "a song in hand"),
            ("◷", "time left"),
            ("›", "the chosen card or line"),
            ("━▶ ▼", "songs move to the next stage"),
        ],
    },
];
