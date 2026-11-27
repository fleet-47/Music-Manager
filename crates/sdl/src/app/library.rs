//! The library chooser (F12): the libraries with their totals, the chosen one marked, and a way
//! to make a new one.

use sdl_core::{Command, State};
use sdl_form::{Action, Choice, Description, Field, Input, Reaction};

use super::popup::Popup;
use super::{App, Cmd};

/// The radio group of libraries.
const LIBRARY: &str = "library";
/// The new library's name.
const NAME: &str = "name";
/// The id of the "New library…" option.
const NEW: &str = "new";

/// The chooser as the state and the input say it is.
pub(super) fn describe(state: &State, input: &Input) -> Description {
    let mut options: Vec<Choice> = state
        .libraries
        .iter()
        .enumerate()
        .map(|(at, library)| {
            let songs =
                sdl_core::words::thousands(usize::try_from(library.songs).unwrap_or(usize::MAX));
            let detail = if library.reachable {
                format!("{songs} songs")
            } else {
                format!("{songs} songs · folder not found")
            };
            Choice::new(at.to_string(), library.name.clone()).with_detail(detail)
        })
        .collect();
    options.push(Choice::new(NEW, "New library…"));
    let mut description = Description::new("Library")
        .field(Field::radio(LIBRARY, "Libraries").options(options))
        .primary("Choose");
    if input.chosen(LIBRARY) == Some(NEW) {
        let typed = input.text(NAME).trim();
        let lowered = typed.to_lowercase();
        let taken = state
            .libraries
            .iter()
            .any(|library| library.name.to_lowercase() == lowered);
        let mut field = Field::text(NAME, "Name");
        if taken {
            field = field.message(format!(
                "A library named {typed} already exists. Choose another name."
            ));
        }
        description = description
            .field(field)
            .primary("Make library")
            .may_continue(!typed.is_empty() && !taken);
    }
    description
}

impl App {
    /// Open the chooser with the chosen library marked.
    pub(super) fn open_libraries(&mut self) {
        let mut input = Input::new();
        let at = self
            .state
            .libraries
            .iter()
            .position(|library| library.id == self.state.chosen);
        if let Some(at) = at {
            input.set_chosen(LIBRARY, &at.to_string());
        }
        self.popups.push(Popup::Library(input));
    }

    /// Give the chooser one event.
    pub(super) fn feed_library(&mut self, mut input: Input, action: Action<'_>) -> Vec<Cmd> {
        let description = describe(&self.state, &input);
        match sdl_form::update(&description, &mut input, action) {
            Reaction::Continue => {
                let command = match input.chosen(LIBRARY) {
                    Some(NEW) => Some(Command::MakeLibrary(input.text(NAME).trim().to_owned())),
                    Some(at) => at
                        .parse::<usize>()
                        .ok()
                        .and_then(|at| self.state.libraries.get(at))
                        .map(|library| Command::ChooseLibrary(library.id.clone())),
                    None => None,
                };
                if let Some(command) = command {
                    return vec![Cmd::Send(command)];
                }
                self.popups.push(Popup::Library(input));
                Vec::new()
            }
            Reaction::Cancel => Vec::new(),
            _ => {
                self.popups.push(Popup::Library(input));
                Vec::new()
            }
        }
    }
}
