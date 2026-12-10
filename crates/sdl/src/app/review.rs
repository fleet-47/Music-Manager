//! Review (F8): the held songs as a form's list, one song's detail as a form with a radio group,
//! and what each means as commands.

use std::collections::BTreeMap;
use std::time::Duration;

use sdl_core::{Candidate, Command, HeldSong, ReviewChoice, SongId, SongList, State};
use sdl_form::{Action, Choice, Description, Field, Input, Part, Reaction};

use super::forms;
use super::popup::{Popup, ReviewDetail, ReviewPopup};
use super::{App, Cmd};

/// The list of held songs.
const SONGS: &str = "songs";
/// The detail's radio group.
const CHOICE: &str = "choice";
/// The detail's pasted link.
const PASTED: &str = "pasted";
const OWN_AUDIO: &str = "own-audio";
const PASTE: &str = "paste";
const LATER: &str = "later";
const NEVER: &str = "never";

/// How far a candidate's length may differ from the wanted one before it is flagged (F3).
const LENGTH_SLACK: Duration = Duration::from_secs(3);

/// The held songs the state holds for Review.
pub(super) fn held(state: &State) -> &[HeldSong] {
    match &state.songs_open {
        Some(SongList::Review(songs)) => songs,
        _ => &[],
    }
}

/// `3:34`.
fn minutes(duration: Duration) -> String {
    let secs = duration.as_secs();
    format!(
        "{}:{:02}",
        secs.checked_div(60).unwrap_or(0),
        secs.checked_rem(60).unwrap_or(0)
    )
}

/// What a choice says in the list, in words; `None` for leaving it for later.
fn choice_words(choice: &ReviewChoice) -> Option<String> {
    match choice {
        ReviewChoice::Candidate(candidate) => Some(format!(
            "→ {} · {}",
            candidate.title,
            candidate.artists.join(", ")
        )),
        ReviewChoice::OwnAudio => Some("→ link's own audio".to_owned()),
        ReviewChoice::PastedLink(_) => Some("→ pasted link".to_owned()),
        ReviewChoice::Never => Some("→ never".to_owned()),
        ReviewChoice::Later => None,
    }
}

/// The songs the owner has decided something for, in the state's order.
fn decided(
    songs: &[HeldSong],
    chosen: &BTreeMap<SongId, ReviewChoice>,
) -> Vec<(SongId, ReviewChoice)> {
    songs
        .iter()
        .filter_map(|song| {
            chosen
                .get(&song.id)
                .filter(|choice| **choice != ReviewChoice::Later)
                .map(|choice| (song.id.clone(), choice.clone()))
        })
        .collect()
}

fn list(songs: &[HeldSong], chosen: &BTreeMap<SongId, ReviewChoice>) -> Description {
    let rows = songs
        .iter()
        .map(|song| {
            let detail = chosen
                .get(&song.id)
                .and_then(choice_words)
                .unwrap_or_else(|| {
                    song.sources
                        .iter()
                        .map(|source| crate::glyph::source(source.kind))
                        .collect::<Vec<_>>()
                        .join(" ")
                });
            Choice::from_parts(
                song.id.0.clone(),
                vec![
                    Part::plain(song.song.title.clone()),
                    Part::plain(song.song.artists_joined()),
                ],
            )
            .with_detail(detail)
        })
        .collect();
    let count = decided(songs, chosen).len();
    Description::new("Review")
        .field(
            Field::list(SONGS, "Held songs")
                .options(rows)
                .when_empty("Nothing is waiting. A song comes here when no match is close enough."),
        )
        .primary(format!("Apply {count} chosen"))
        .may_continue(count > 0)
}

/// A candidate as a choice: title, artists, album and length, the parts that differ from what was
/// wanted flagged.
fn candidate_choice(wanted: &sdl_core::WantedSong, candidate: &Candidate) -> Choice {
    let same = |a: &str, b: &str| a.eq_ignore_ascii_case(b);
    let part = |text: String, differs: bool| {
        if differs {
            Part::flagged(text)
        } else {
            Part::plain(text)
        }
    };
    let artists = candidate.artists.join(", ");
    let mut parts = vec![
        part(
            candidate.title.clone(),
            !same(&candidate.title, &wanted.title),
        ),
        part(artists.clone(), !same(&artists, &wanted.artists_joined())),
    ];
    if let Some(album) = &candidate.album {
        parts.push(part(
            album.clone(),
            wanted
                .album
                .as_deref()
                .is_none_or(|wanted| !same(wanted, album)),
        ));
    }
    if let Some(duration) = candidate.duration {
        let differs = wanted
            .duration
            .is_none_or(|wanted| wanted.abs_diff(duration) > LENGTH_SLACK);
        parts.push(part(minutes(duration), differs));
    }
    Choice::from_parts(candidate.video_id.clone(), parts)
}

fn detail(song: &HeldSong, input: &Input) -> Description {
    let wanted = &song.song;
    let mut said = vec![wanted.title.clone(), wanted.artists_joined()];
    said.extend(wanted.album.clone());
    said.extend(wanted.duration.map(minutes));
    let mut options: Vec<Choice> = song
        .candidates
        .iter()
        .map(|candidate| candidate_choice(wanted, candidate))
        .collect();
    if wanted.is_from_link() {
        options.push(Choice::new(OWN_AUDIO, "Use the link's own audio"));
    }
    options.push(Choice::new(PASTE, "Paste a link"));
    options.push(Choice::new(LATER, "Leave for later"));
    options.push(Choice::new(NEVER, "Never download"));
    let mut description = Description::new("Review")
        .notes(vec![
            format!("Wanted: {}", said.join(" · ")),
            song.reason.clone(),
        ])
        .field(Field::radio(CHOICE, "Use").options(options))
        .primary("Done");
    if input.chosen(CHOICE) == Some(PASTE) {
        let typed = input.text(PASTED);
        let refused = (!typed.is_empty()).then(|| forms::refusal(typed)).flatten();
        let mut field = Field::text(PASTED, "Link").placeholder("Paste a link");
        if let Some(message) = &refused {
            field = field.message(message.clone());
        }
        description = description
            .field(field)
            .may_continue(!typed.is_empty() && refused.is_none());
    }
    description
}

/// Review as the state and the popup say it is: one song's detail while it is shown, else the
/// list.
pub(super) fn describe<'a>(state: &State, popup: &'a ReviewPopup) -> (Description, &'a Input) {
    if !matches!(state.songs_open, Some(SongList::Review(_))) {
        let loading = Description::new("Review")
            .busy("Loading")
            .may_continue(false);
        return (loading, &popup.list);
    }
    let songs = held(state);
    if let Some(shown) = &popup.detail
        && let Some(song) = songs.iter().find(|song| song.id == shown.song)
    {
        return (detail(song, &shown.input), &shown.input);
    }
    (list(songs, &popup.chosen), &popup.list)
}

/// What the detail's input chose, as the choice it stands for.
fn choice_of(song: &HeldSong, input: &Input) -> Option<ReviewChoice> {
    Some(match input.chosen(CHOICE)? {
        OWN_AUDIO => ReviewChoice::OwnAudio,
        PASTE => ReviewChoice::PastedLink(input.text(PASTED).to_owned()),
        LATER => ReviewChoice::Later,
        NEVER => ReviewChoice::Never,
        id => ReviewChoice::Candidate(
            song.candidates
                .iter()
                .find(|candidate| candidate.video_id == id)?
                .clone(),
        ),
    })
}

/// Filter Review's list to `title`, so it opens on that song.
pub(super) fn filter_to(popup: &mut ReviewPopup, title: &str) {
    popup.list.set_filter(SONGS, title);
}

impl ReviewPopup {
    /// Bring the popup in line with the state: choices for songs that left are dropped, and a
    /// detail whose song left is closed.
    pub(super) fn prepare(&mut self, state: &State) {
        // Only against Review's own songs: before they arrive nothing is dropped.
        if !matches!(state.songs_open, Some(SongList::Review(_))) {
            return;
        }
        let songs = held(state);
        self.chosen
            .retain(|id, _| songs.iter().any(|song| song.id == *id));
        if self
            .detail
            .as_ref()
            .is_some_and(|shown| !songs.iter().any(|song| song.id == shown.song))
        {
            self.detail = None;
        }
    }
}

/// The detail of `song` with what was chosen for it so far, if anything.
fn detail_of(song: &SongId, chosen: &BTreeMap<SongId, ReviewChoice>) -> ReviewDetail {
    let mut input = Input::new();
    if let Some(choice) = chosen.get(song) {
        let id = match choice {
            ReviewChoice::Candidate(candidate) => candidate.video_id.clone(),
            ReviewChoice::OwnAudio => OWN_AUDIO.to_owned(),
            ReviewChoice::PastedLink(link) => {
                input.set_text(PASTED, link);
                PASTE.to_owned()
            }
            ReviewChoice::Later => LATER.to_owned(),
            ReviewChoice::Never => NEVER.to_owned(),
        };
        input.set_chosen(CHOICE, &id);
    }
    ReviewDetail {
        song: song.clone(),
        input,
    }
}

/// What one key chooses in a song's detail (C3): `1` to `9` that candidate, `l` later, `n`
/// never; `None` for any other key.
fn quick_choice(song: &HeldSong, code: crossterm::event::KeyCode) -> Option<ReviewChoice> {
    use crossterm::event::KeyCode;
    match code {
        KeyCode::Char('l') => Some(ReviewChoice::Later),
        KeyCode::Char('n') => Some(ReviewChoice::Never),
        KeyCode::Char(digit @ '1'..='9') => {
            let at = usize::try_from(digit.to_digit(10)?).ok()?.checked_sub(1)?;
            song.candidates
                .get(at)
                .cloned()
                .map(ReviewChoice::Candidate)
        }
        _ => None,
    }
}

/// How many choices, in words: `1 choice`, `12 choices`.
#[must_use]
pub fn choices_words(count: usize) -> String {
    if count == 1 {
        "1 choice".to_owned()
    } else {
        format!("{} choices", sdl_core::words::thousands(count))
    }
}

/// The choices made in `popup` that Apply would send.
#[must_use]
pub fn to_apply(state: &State, popup: &ReviewPopup) -> Vec<(SongId, ReviewChoice)> {
    decided(held(state), &popup.chosen)
}

impl App {
    /// One key in a song's detail that chooses for it and moves on to the next held song, or
    /// back to the list after the last; `None` when the key is not one of those, or the
    /// keyboard is in the pasted link's box.
    fn quick_pick(&self, popup: &mut ReviewPopup, action: &Action<'_>) -> Option<()> {
        let Action::Key(key) = action else {
            return None;
        };
        let shown = popup.detail.as_ref()?;
        let songs = held(&self.state);
        let at = songs.iter().position(|song| song.id == shown.song)?;
        let song = songs.get(at)?;
        let (description, _) = describe(&self.state, popup);
        if shown.input.focus(&description) == sdl_form::Focus::Field(PASTED) {
            return None;
        }
        let choice = quick_choice(song, key.code)?;
        popup.chosen.insert(song.id.clone(), choice);
        popup.detail = songs
            .get(at.saturating_add(1))
            .map(|next| detail_of(&next.id, &popup.chosen));
        Some(())
    }

    /// Open Review for the chosen source line, or for all of them.
    pub(super) fn open_review(&mut self) -> Vec<Cmd> {
        self.popups.push(Popup::Review(ReviewPopup::default()));
        vec![Cmd::Send(Command::OpenReview(self.source.clone()))]
    }

    /// Give Review one event.
    pub(super) fn feed_review(&mut self, mut popup: ReviewPopup, action: Action<'_>) -> Vec<Cmd> {
        popup.prepare(&self.state);
        // `o` opens the focused candidate in the browser.
        if let Action::Key(key) = &action
            && key.code == crossterm::event::KeyCode::Char('o')
            && let Some(url) = self.focused_candidate_url(&popup)
        {
            self.popups.push(Popup::Review(popup));
            return vec![Cmd::Open(url)];
        }
        if self.quick_pick(&mut popup, &action).is_some() {
            self.popups.push(Popup::Review(popup));
            return Vec::new();
        }
        let (description, input) = describe(&self.state, &popup);
        let description = crate::view::popups::fitted(description, input, self.size);
        let reaction = match popup.detail.as_mut() {
            Some(shown) => sdl_form::update(&description, &mut shown.input, action),
            None => sdl_form::update(&description, &mut popup.list, action),
        };
        // Esc in the list with choices made asks whether to apply them.
        if reaction == Reaction::Cancel
            && popup.detail.is_none()
            && !to_apply(&self.state, &popup).is_empty()
        {
            self.popups.push(Popup::Review(popup));
            self.popups.push(Popup::ApplyChoices { yes: true });
            return Vec::new();
        }
        let commands = self.review_reaction(&mut popup, reaction);
        if let Some(commands) = commands {
            return commands;
        }
        self.popups.push(Popup::Review(popup));
        Vec::new()
    }

    /// The address of the candidate the detail's radio group is on, when the keyboard is on it.
    fn focused_candidate_url(&self, popup: &ReviewPopup) -> Option<String> {
        let shown = popup.detail.as_ref()?;
        let song = held(&self.state)
            .iter()
            .find(|song| song.id == shown.song)?;
        let (description, _) = describe(&self.state, popup);
        if shown.input.focus(&description) != sdl_form::Focus::Field(CHOICE) {
            return None;
        }
        let id = shown.input.chosen(CHOICE)?;
        song.candidates
            .iter()
            .find(|candidate| candidate.video_id == id)
            .map(Candidate::url)
    }

    /// What a reaction means. `Some(commands)` closes Review; `None` keeps it open.
    fn review_reaction(&mut self, popup: &mut ReviewPopup, reaction: Reaction) -> Option<Vec<Cmd>> {
        let songs = held(&self.state);
        match (reaction, popup.detail.take()) {
            (Reaction::Activated { id, .. }, None) => {
                popup.detail = Some(detail_of(&SongId(id), &popup.chosen));
                None
            }
            (Reaction::Continue, Some(shown)) => {
                if let Some(choice) = songs
                    .iter()
                    .find(|song| song.id == shown.song)
                    .and_then(|song| choice_of(song, &shown.input))
                {
                    popup.chosen.insert(shown.song, choice);
                }
                None
            }
            (Reaction::Cancel, Some(_)) => None,
            (Reaction::Continue, None) => Some(vec![Cmd::Send(Command::ApplyReview(decided(
                songs,
                &popup.chosen,
            )))]),
            (Reaction::Cancel, None) => Some(vec![Cmd::Send(Command::CloseReview)]),
            (_, shown) => {
                popup.detail = shown;
                None
            }
        }
    }
}
