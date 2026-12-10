//! The Destinations form (F10): where to send, what, in which format; each change sends what is
//! on show, and the plan the state then holds is the summary.

use std::path::PathBuf;

use sdl_core::{
    Command, Destination, DestinationAnswer, DestinationChoice, DestinationKind, Device, Format,
    PlanStatus, PlanSummary, Quality, Selection, State,
};
use sdl_form::{Action, Choice, Description, Field, Input, Reaction};

use super::popup::{DestinationsPopup, Popup};
use super::{App, Cmd};

const DESTINATION: &str = "destination";
const FOLDER: &str = "folder";
const WHAT: &str = "what";
const FORMAT: &str = "format";
const QUALITY: &str = "quality";
const COVER: &str = "cover";
/// The id of the "New folder…" option.
const NEW: &str = "new";
/// The id of the whole library among the playlists.
const WHOLE: &str = "whole";
/// What the new folder's field offers.
const DEFAULT_FOLDER: &str = "~/Music-converted";

/// The ids of the format options, in the order of [`Format::DEVICE`].
const FORMATS: [&str; 3] = ["as-is", "mp3", "m4a"];
/// The ids of the quality options, in the order of [`Quality::ALL`].
const QUALITIES: [&str; 3] = ["high", "medium", "small"];

fn format_of(id: &str) -> Option<Format> {
    FORMATS
        .iter()
        .position(|each| *each == id)
        .and_then(|at| Format::DEVICE.get(at).copied())
        .flatten()
}

fn quality_of(id: &str) -> Quality {
    QUALITIES
        .iter()
        .position(|each| *each == id)
        .and_then(|at| Quality::ALL.get(at).copied())
        .unwrap_or_default()
}

/// `~/Music-converted` as a path: the leading `~` is the home folder.
fn expand(typed: &str) -> PathBuf {
    let typed = typed.trim();
    let typed = if typed.is_empty() {
        DEFAULT_FOLDER
    } else {
        typed
    };
    match (typed.strip_prefix("~/"), std::env::var_os("HOME")) {
        (Some(rest), Some(home)) => PathBuf::from(home).join(rest),
        _ => PathBuf::from(typed),
    }
}

fn player<'a>(state: &'a State, id: &str) -> Option<&'a Device> {
    state.players.iter().find(|player| player.id() == id)
}

/// The destination and choices the input has on show.
fn answer(state: &State, input: &Input) -> Option<DestinationAnswer> {
    let id = input.chosen(DESTINATION)?;
    let destination = if id == NEW {
        Destination::folder(&expand(input.text(FOLDER)))
    } else if let Some(device) = player(state, id) {
        Destination::player(device)
    } else {
        state
            .destinations
            .lines
            .iter()
            .find(|line| {
                line.destination.kind == DestinationKind::Folder && line.destination.id.0 == id
            })?
            .destination
            .clone()
    };
    let ticked = input.ticked(WHAT);
    let format = input.chosen(FORMAT).and_then(format_of);
    Some(DestinationAnswer {
        destination,
        choice: DestinationChoice {
            what: Selection {
                whole_library: ticked.contains(&WHOLE),
                playlists: ticked
                    .into_iter()
                    .filter(|each| *each != WHOLE)
                    .map(str::to_owned)
                    .collect(),
            },
            format,
            quality: input
                .chosen(QUALITY)
                .map_or_else(Quality::default, quality_of),
            keep_cover: input.flag(COVER),
        },
    })
}

fn summary(plan: &PlanSummary, name: &str, without_genre: u64) -> String {
    let about = if plan.estimated { "about " } else { "" };
    let mut text = format!(
        "{}, {about}{} to copy · {} already there",
        sdl_core::words::files(plan.files),
        crate::fmt::bytes(plan.bytes),
        sdl_core::words::thousands(plan.already),
    );
    if let Some(free) = plan.free_bytes {
        text = format!("{text} · {} free on {name}", crate::fmt::bytes(free));
    }
    if plan.missing > 0 {
        text = format!(
            "{text} · {} not found in the library",
            sdl_core::words::thousands(plan.missing)
        );
    }
    if without_genre > 0 {
        text = format!(
            "{text} · {} songs have no genre yet and will be copied without one",
            sdl_core::words::thousands(usize::try_from(without_genre).unwrap_or(usize::MAX))
        );
    }
    text
}

/// The destination dropdown's options: mounted players with free space, players not mounted,
/// remembered folders, and a new folder.
fn destinations(state: &State) -> Vec<Choice> {
    let mounted = state
        .players
        .iter()
        .filter(|player| player.not_mounted.is_none());
    let away = state
        .players
        .iter()
        .filter(|player| player.not_mounted.is_some());
    let mut options: Vec<Choice> = mounted
        .map(|device| {
            Choice::new(device.id(), device.label())
                .with_detail(format!("{} free", crate::fmt::bytes(device.free_bytes)))
        })
        .collect();
    options.extend(away.map(|device| Choice::new(device.id(), device.label())));
    options.extend(
        state
            .destinations
            .lines
            .iter()
            .filter(|line| line.destination.kind == DestinationKind::Folder)
            .map(|line| Choice::new(line.destination.id.0.clone(), line.destination.name.clone())),
    );
    options.push(Choice::new(NEW, "New folder…"));
    options
}

/// The form as the state and the input say it is.
pub(super) fn describe(state: &State, input: &Input) -> Description {
    let Some(form) = &state.destinations_form else {
        return Description::new("Destinations")
            .busy("Opening")
            .may_continue(false);
    };
    let is_player = input
        .chosen(DESTINATION)
        .is_some_and(|id| player(state, id).is_some());
    let mut notes = Vec::new();
    if state.players.is_empty() {
        notes.push("No device found. Plug one in.".to_owned());
    }
    notes.push("Playlists are .m3u8 files a player must support.".to_owned());
    if is_player {
        notes.push("A Disc shows a changed playlist as a numbered copy.".to_owned());
        notes.push("Every sync ends with a clean-up that empties the player's Trash.".to_owned());
    }
    let other_library = input
        .chosen(DESTINATION)
        .and_then(|id| {
            state
                .destinations
                .lines
                .iter()
                .find(|line| line.destination.id.0 == id)
        })
        .and_then(|line| line.other_library.as_deref());
    if let Some(other) = other_library {
        notes.push(format!(
            "Last synced from the library {other}: the two will be merged there."
        ));
    }
    let mut what = vec![Choice::new(WHOLE, "Whole library")];
    what.extend(
        form.playlists
            .iter()
            .map(|name| Choice::new(name.clone(), name.clone())),
    );
    let formats = Format::DEVICE
        .iter()
        .zip(FORMATS)
        .map(|(format, id)| Choice::new(id, Format::device_label(*format)))
        .collect();
    let mut description = Description::new("Destinations")
        .notes(notes)
        .field(Field::dropdown(DESTINATION, "Destination").options(destinations(state)));
    if input.chosen(DESTINATION) == Some(NEW) {
        description =
            description.field(Field::folder(FOLDER, "Folder").placeholder(DEFAULT_FOLDER));
    }
    description = description
        .field(Field::ticks(WHAT, "What").options(what))
        .field(Field::radio(FORMAT, "Format").options(formats));
    let converting = input.chosen(FORMAT).and_then(format_of);
    if let Some(format) = converting {
        let qualities = Quality::ALL
            .iter()
            .zip(QUALITIES)
            .map(|(quality, id)| Choice::new(id, quality.label(format)))
            .collect();
        description = description
            .field(Field::radio(QUALITY, "Quality").options(qualities))
            .field(Field::toggle(COVER, "Keep cover art"));
    }
    description = description.primary("Start");
    let name = answer(state, input).map(|shown| shown.destination.name);
    match (&form.plan, name) {
        (Some(PlanStatus::Ready(plan)), name) => {
            let mut missing = Vec::new();
            if let Some(refusal) = &plan.refusal {
                missing.push(refusal.clone());
            }
            if !plan.fits() {
                missing.push(format!(
                    "Not enough room: {} to copy, {} free.",
                    crate::fmt::bytes(plan.bytes),
                    crate::fmt::bytes(plan.free_bytes.unwrap_or(0)),
                ));
            }
            description
                .summary(summary(
                    plan,
                    &name.unwrap_or_default(),
                    state.destinations.waiting_for_genre,
                ))
                .missing(missing)
                .may_continue(plan.can_start())
        }
        // Nothing to work out until a destination is chosen.
        (_, None) => description
            .summary("Choose a destination")
            .may_continue(false),
        (Some(PlanStatus::Working) | None, _) => description
            .busy("Working out what to copy")
            .may_continue(false),
    }
}

impl DestinationsPopup {
    /// A form for the destination line the keyboard is on, with what the line remembers (F10):
    /// what, format, quality and cover; a destination never set up has the default choice.
    pub(super) fn new(state: &State, line: Option<usize>) -> Self {
        let mut input = Input::new();
        let line = line.and_then(|at| state.destinations.lines.get(at));
        let choice = line.map(|line| line.choice.clone()).unwrap_or_default();
        if let Some(line) = line {
            input.set_chosen(DESTINATION, &line.destination.id.0);
            // Opened on a line: Enter starts it as soon as its plan is ready.
            input.set_focus(sdl_form::Focus::Primary);
        }
        let format = FORMATS
            .iter()
            .zip(Format::DEVICE)
            .find(|(_, each)| *each == choice.format)
            .map_or(FORMATS[0], |(id, _)| id);
        input.set_chosen(FORMAT, format);
        let mut what: Vec<&str> = Vec::new();
        if choice.what.whole_library {
            what.push(WHOLE);
        }
        what.extend(choice.what.playlists.iter().map(String::as_str));
        input.set_ticked(WHAT, &what);
        let quality = QUALITIES
            .iter()
            .zip(Quality::ALL)
            .find(|(_, each)| *each == choice.quality)
            .map_or(QUALITIES[0], |(id, _)| id);
        input.set_chosen(QUALITY, quality);
        input.set_flag(COVER, choice.keep_cover);
        Self {
            input,
            seen: false,
            shown: false,
        }
    }
}

impl App {
    /// Open the form for the destination line the keyboard is on.
    pub(super) fn open_destinations(&mut self) -> Vec<Cmd> {
        let form = DestinationsPopup::new(&self.state, self.destination_index());
        self.popups.push(Popup::Destinations(form));
        let mut commands = vec![Cmd::Send(Command::OpenDestinations)];
        commands.extend(self.sync_popups());
        commands
    }

    /// Say what the form has on show.
    pub(super) fn show_destination(state: &State, input: &Input) -> Vec<Cmd> {
        answer(state, input)
            .map(|shown| Cmd::Send(Command::ShowDestination(shown)))
            .into_iter()
            .collect()
    }

    /// Give the form one event.
    pub(super) fn feed_destinations(
        &mut self,
        mut form: DestinationsPopup,
        action: Action<'_>,
    ) -> Vec<Cmd> {
        let description =
            crate::view::popups::fitted(describe(&self.state, &form.input), &form.input, self.size);
        let reaction = sdl_form::update(&description, &mut form.input, action);
        let (commands, keep) = match reaction {
            Reaction::Changed(_) => (Self::show_destination(&self.state, &form.input), true),
            Reaction::Continue => {
                // The card's head follows the destination started.
                if let Some(shown) = answer(&self.state, &form.input) {
                    self.destination = Some(shown.destination.id);
                }
                (vec![Cmd::Send(Command::StartSyncOut)], false)
            }
            Reaction::Cancel => (vec![Cmd::Send(Command::CloseDestinations)], false),
            _ => (Vec::new(), true),
        };
        if keep {
            self.popups.push(Popup::Destinations(form));
        }
        commands
    }
}
