//! The forms: each is described afresh from the state and the form's input, and what a form's
//! reaction means is turned into commands here.

use sdl_core::{Command, Device, ImportChoice, SignInState, SourceId, State};
use sdl_form::{Choice, Description, Field, Input};

use super::popup::{Popup, SourcesPopup};

/// The tick list of lists to sync.
const LISTS: &str = "lists";
/// The player to import from.
const IMPORT: &str = "import";
/// The folders of that player to import.
const FOLDERS: &str = "folders";
/// The id of "None" in the import dropdown.
const NO_IMPORT: &str = "none";

/// The players that are mounted, which is what can be imported from.
fn mounted(state: &State) -> impl Iterator<Item = &Device> {
    state
        .players
        .iter()
        .filter(|player| player.not_mounted.is_none())
}

/// The top-level folders of a player, without the dot names.
fn folders_of(player: &Device) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(&player.mount_point) else {
        return Vec::new();
    };
    let mut folders: Vec<String> = entries
        .filter_map(Result::ok)
        .filter(|entry| entry.path().is_dir())
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| !name.starts_with('.'))
        .collect();
    folders.sort();
    folders
}

/// The player the import dropdown has chosen.
fn import_player<'a>(state: &'a State, input: &Input) -> Option<&'a Device> {
    let chosen = input.chosen(IMPORT).filter(|id| *id != NO_IMPORT)?;
    mounted(state).find(|player| player.id() == chosen)
}

impl SourcesPopup {
    /// Set the ticks from the state the first time its lists are there: what was ticked before
    /// (the Sources card's lines), else Liked Songs (F4).
    pub fn prepare(&mut self, state: &State) {
        let Some(form) = &state.sources_form else {
            return;
        };
        if self.prepared || form.lists.is_empty() {
            return;
        }
        self.prepared = true;
        let before: Vec<&str> = state
            .sources
            .lines
            .iter()
            .map(|line| line.id.0.as_str())
            .collect();
        if before.is_empty() {
            self.input.set_ticked(LISTS, &[sdl_core::LIKED_SONGS_ID]);
        } else {
            self.input.set_ticked(LISTS, &before);
        }
        self.input.set_chosen(IMPORT, NO_IMPORT);
    }
}

/// The Sources form as the state and the input say it is (F4).
pub(super) fn sources(state: &State, input: &Input) -> Description {
    let Some(form) = &state.sources_form else {
        return Description::new("Sources")
            .busy("Opening")
            .may_continue(false);
    };
    match form.sign_in {
        SignInState::NeedsBrowser => {
            Description::new("Sign in").notes(vec!["Sync opens your browser to sign in".to_owned()])
        }
        SignInState::WaitingForBrowser => Description::new("Sign in")
            .busy("Waiting for you to allow access in the browser")
            .may_continue(false),
        SignInState::SignedIn if form.lists.is_empty() => Description::new("Sources")
            .busy("Reading your lists")
            .may_continue(false),
        SignInState::SignedIn => {
            let lists = form
                .lists
                .iter()
                .map(|list| {
                    Choice::new(list.id.clone(), list.name.clone())
                        .with_detail(format!("{} songs", sdl_core::words::thousands(list.count)))
                })
                .collect();
            let mut players = vec![Choice::new(NO_IMPORT, "None")];
            players.extend(mounted(state).map(|player| Choice::new(player.id(), player.label())));
            let description = Description::new("Sources")
                .field(Field::ticks(LISTS, "Sync").options(lists))
                .field(Field::dropdown(IMPORT, "Import from").options(players))
                .primary("Start");
            match import_player(state, input) {
                Some(player) => {
                    let folders = folders_of(player)
                        .into_iter()
                        .map(|name| Choice::new(name.clone(), name))
                        .collect();
                    description.field(
                        Field::ticks(FOLDERS, "Folders")
                            .options(folders)
                            .when_empty("No folders on it"),
                    )
                }
                None => description,
            }
        }
    }
}

/// What Start sends from the Sources form: the ticked lists and the import choice.
pub(super) fn start_sources(state: &State, input: &Input) -> Command {
    let ticked = input
        .ticked(LISTS)
        .into_iter()
        .map(|id| SourceId(id.to_owned()))
        .collect();
    let import = import_player(state, input).map(|player| ImportChoice {
        player: player.clone(),
        folders: input
            .ticked(FOLDERS)
            .into_iter()
            .map(str::to_owned)
            .collect(),
    });
    Command::StartSourcesSync { ticked, import }
}

/// The paste box's text field.
const LINKS: &str = "links";

/// The links in `text`: what stands between spaces, line breaks and commas, each once, in the
/// order given (F5).
#[must_use]
pub fn links(text: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for part in text.split(|c: char| c.is_whitespace() || c == ',') {
        if !part.is_empty() && !found.iter().any(|link| link == part) {
            found.push(part.to_owned());
        }
    }
    found
}

/// Why `link` is not taken, in plain words; `None` when it is.
pub(super) fn refusal(link: &str) -> Option<String> {
    let lower = link.to_ascii_lowercase();
    let Some(rest) = lower
        .strip_prefix("https://")
        .or_else(|| lower.strip_prefix("http://"))
    else {
        return Some(format!("{link} is not an http or https link."));
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host = host.rsplit('@').next().unwrap_or(host);
    let host = host.split(':').next().unwrap_or(host);
    if host == "spotify.com" || host.ends_with(".spotify.com") || host == "spotify.link" {
        return Some(format!(
            "{link} is a Spotify link. Spotify lists come in through Sources."
        ));
    }
    None
}

/// The first link the box would refuse, in plain words.
fn first_refusal(text: &str) -> Option<String> {
    links(text).iter().find_map(|link| refusal(link))
}

/// The paste box (F5).
pub(super) fn paste(input: &Input) -> Description {
    let text = input.text(LINKS);
    let refused = first_refusal(text);
    let mut field = Field::text(LINKS, "Links")
        .placeholder("Paste links, separated by spaces, line breaks or commas");
    if let Some(message) = &refused {
        field = field.message(message.clone());
    }
    Description::new("Paste links")
        .field(field)
        .primary("Add")
        .may_continue(refused.is_none() && !links(text).is_empty())
}

/// The links the paste box adds.
pub(super) fn pasted(input: &Input) -> Vec<String> {
    links(input.text(LINKS))
}

/// A form popup as the state says it is now, with its input; `None` for a popup that is not a
/// form.
#[must_use]
pub fn describe<'a>(state: &State, popup: &'a Popup) -> Option<(Description, &'a Input)> {
    match popup {
        Popup::Sources(form) => Some((sources(state, &form.input), &form.input)),
        Popup::Paste(input) => Some((paste(input), input)),
        Popup::Destinations(form) => Some((
            super::destinations::describe(state, &form.input),
            &form.input,
        )),
        Popup::Library(input) => Some((super::library::describe(state, input), input)),
        Popup::Review(popup) => Some(super::review::describe(state, popup)),
        Popup::Help { .. } | Popup::Attention { .. } | Popup::Eject(_) | Popup::Quit { .. } => None,
    }
}
