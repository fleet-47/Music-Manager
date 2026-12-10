//! The form kit through its two calls only: a description and an input go into `render` and out
//! come a drawn buffer and the places it drew; an input, a description and an action go into
//! `update` and out come a reaction and the changed input.

use crossterm::event::{
    KeyCode, KeyEvent, KeyEventKind, KeyEventState, KeyModifiers, MouseButton, MouseEvent,
    MouseEventKind,
};
use ratatui::layout::Rect;
use ratatui::{Terminal, backend::TestBackend};
use sdl_form::{
    Action, Choice, Description, Field, Focus, FormStyle, HitMap, Input, Reaction, Target, render,
    update,
};

type TestResult = Result<(), Box<dyn std::error::Error>>;

/// A drawn form: its text, line by line.
struct Drawn {
    lines: Vec<String>,
    hits: HitMap<Target>,
}

impl Drawn {
    fn text(&self) -> String {
        self.lines.join("\n")
    }

    fn shows(&self, needle: &str) -> bool {
        self.text().contains(needle)
    }

    /// The row (counted from the top) of the first line holding `needle`.
    fn area(&self, target: &Target) -> Result<Rect, String> {
        self.hits
            .area_of(target)
            .ok_or_else(|| format!("{target:?} was not drawn"))
    }

    /// A left click or a wheel turn on the first rectangle drawn for `target`.
    fn mouse(
        &self,
        description: &Description,
        input: &mut Input,
        target: &Target,
        kind: MouseEventKind,
    ) -> Result<Reaction, String> {
        let at = self.area(target)?;
        let event = MouseEvent {
            kind,
            column: at.x,
            row: at.y,
            modifiers: KeyModifiers::NONE,
        };
        Ok(update(description, input, Action::Mouse(event, &self.hits)))
    }

    fn click(
        &self,
        description: &Description,
        input: &mut Input,
        target: &Target,
    ) -> Result<Reaction, String> {
        self.mouse(
            description,
            input,
            target,
            MouseEventKind::Down(MouseButton::Left),
        )
    }

    fn row_of(&self, needle: &str) -> Option<usize> {
        self.lines.iter().position(|line| line.contains(needle))
    }
}

fn draw(
    description: &Description,
    input: &Input,
    width: u16,
    height: u16,
) -> Result<Drawn, Box<dyn std::error::Error>> {
    let mut hits = HitMap::new();
    let mut terminal = Terminal::new(TestBackend::new(width, height))?;
    terminal.draw(|frame| {
        let area = frame.area();
        hits = render(
            description,
            input,
            area,
            frame.buffer_mut(),
            &FormStyle::default(),
        );
    })?;
    let buffer = terminal.backend().buffer().clone();
    let cells: Vec<&str> = buffer
        .content()
        .iter()
        .map(ratatui::buffer::Cell::symbol)
        .collect();
    let lines = cells
        .chunks(usize::from(width.max(1)))
        .map(|row| row.concat().trim_end().to_owned())
        .collect();
    Ok(Drawn { lines, hits })
}

#[test]
fn render_draws_fields_notes_summary_what_is_missing_busy_line_and_buttons() -> TestResult {
    let description = Description::new("Add a link")
        .notes(vec![
            "Paste one link or several, separated by spaces or line breaks.".to_owned(),
        ])
        .field(Field::text("link", "Link"))
        .summary("3 new of 10")
        .missing(vec!["Paste a link".to_owned()]);
    let mut input = Input::new();
    input.set_text("link", "https://music.example/a");

    let drawn = draw(&description, &input, 40, 14)?;

    // The title is the frame's: the note comes first.
    assert!(!drawn.shows("Add a link"), "{}", drawn.text());
    assert_eq!(drawn.row_of("Paste one link"), Some(0));
    // The note is longer than 40 columns: it wraps over two rows and no word is cut.
    let first = drawn.row_of("Paste one link");
    let last = drawn.row_of("line breaks.");
    assert!(
        first.is_some() && last.is_some() && first < last,
        "{}",
        drawn.text()
    );
    assert!(drawn.shows("spaces or line breaks."), "{}", drawn.text());
    assert!(drawn.shows("Link"));
    assert!(drawn.shows("https://music.example/a"));
    assert!(drawn.shows("3 new of 10"));
    assert!(drawn.shows("· Paste a link"));
    // The buttons keep the last row.
    assert_eq!(drawn.row_of("[ Continue ]  [ Cancel ]"), Some(13));

    let busy = description.busy("Listing your playlists");
    let drawn = draw(&busy, &input, 40, 14)?;
    let line = drawn
        .lines
        .iter()
        .find(|line| line.contains("Listing your playlists"))
        .ok_or("no busy line")?;
    // A braille spinner frame leads the busy line, and the summary gives way to it.
    assert!(
        line.chars()
            .next()
            .is_some_and(|c| ('\u{2800}'..='\u{28ff}').contains(&c))
    );
    assert!(!drawn.shows("3 new of 10"));
    // A busy form with no fields, drawn at the size it asks for, shows its busy line.
    let waiting = Description::new("Sources")
        .busy("Checking your sign-in")
        .may_continue(false);
    let rows = sdl_form::size(&waiting, &input, 40).height;
    let drawn = draw(&waiting, &input, 40, rows)?;
    assert!(drawn.shows("Checking your sign-in"), "{}", drawn.text());
    Ok(())
}

fn press(code: KeyCode) -> Action<'static> {
    Action::Key(KeyEvent {
        code,
        modifiers: KeyModifiers::NONE,
        kind: KeyEventKind::Press,
        state: KeyEventState::NONE,
    })
}

#[test]
fn tab_walks_fields_then_buttons_enter_continues_only_when_allowed_and_escape_clears_then_cancels()
-> TestResult {
    let description = Description::new("Two fields")
        .field(Field::text("a", "A"))
        .field(Field::text("b", "B"))
        .field(Field::ticks("t", "Things").options(vec![]));
    let mut input = Input::new();
    assert_eq!(input.focus(&description), Focus::Field("a"));

    let mut walked = Vec::new();
    for _ in 0..5 {
        assert_eq!(
            update(&description, &mut input, press(KeyCode::Tab)),
            Reaction::Handled
        );
        walked.push(input.focus(&description));
    }
    assert_eq!(
        walked,
        vec![
            Focus::Field("b"),
            Focus::Field("t"),
            Focus::Primary,
            Focus::Cancel,
            Focus::Field("a"),
        ]
    );
    let _ = update(&description, &mut input, press(KeyCode::BackTab));
    assert_eq!(input.focus(&description), Focus::Cancel);
    // The stop the keyboard is on is the one drawn marked.
    input.set_focus(Focus::Field("b"));
    let drawn = draw(&description, &input, 40, 20)?;
    assert!(
        drawn.shows("› B") && !drawn.shows("› A"),
        "{}",
        drawn.text()
    );

    // Down and Up work inside a field only: on a text field, or a button, focus stays.
    input.set_focus(Focus::Field("a"));
    for code in [KeyCode::Down, KeyCode::Up] {
        let _ = update(&description, &mut input, press(code));
        assert_eq!(input.focus(&description), Focus::Field("a"));
    }
    for stop in [Focus::Primary, Focus::Cancel] {
        input.set_focus(stop.clone());
        for code in [KeyCode::Down, KeyCode::Up] {
            let _ = update(&description, &mut input, press(code));
            assert_eq!(input.focus(&description), stop);
        }
    }
    input.set_focus(Focus::Field("a"));
    let _ = update(&description, &mut input, press(KeyCode::Tab));
    let _ = update(&description, &mut input, press(KeyCode::BackTab));
    assert_eq!(input.focus(&description), Focus::Field("a"));

    assert_eq!(
        update(&description, &mut input, press(KeyCode::Enter)),
        Reaction::Continue
    );
    let blocked = description.clone().may_continue(false);
    assert_eq!(
        update(&blocked, &mut input, press(KeyCode::Enter)),
        Reaction::Handled
    );

    input.set_focus(Focus::Field("t"));
    input.set_filter("t", "ab");
    assert_eq!(
        update(&description, &mut input, press(KeyCode::Esc)),
        Reaction::Handled
    );
    assert_eq!(input.filter("t"), "");
    assert_eq!(
        update(&description, &mut input, press(KeyCode::Esc)),
        Reaction::Cancel
    );
    Ok(())
}

#[test]
fn a_text_field_takes_typing_and_a_paste_and_shows_the_descriptions_message_under_it() -> TestResult
{
    let plain = Description::new("Add a link").field(Field::text("link", "Link"));
    let mut input = Input::new();
    for c in "ab".chars() {
        assert_eq!(
            update(&plain, &mut input, press(KeyCode::Char(c))),
            Reaction::Changed("link")
        );
    }
    assert_eq!(input.text("link"), "ab");
    assert_eq!(
        update(&plain, &mut input, press(KeyCode::Backspace)),
        Reaction::Changed("link")
    );
    assert_eq!(input.text("link"), "a");
    // A paste joins its lines with one space and drops those at either end.
    assert_eq!(
        update(
            &plain,
            &mut input,
            Action::Paste(
                "
one
two	three
"
            )
        ),
        Reaction::Changed("link")
    );
    assert_eq!(input.text("link"), "aone two three");

    // A value longer than the row shows its end, so what is typed is seen.
    input.set_text("link", "https://music.example/a/very/long/path/to/the-end");
    let drawn = draw(&plain, &input, 30, 8)?;
    assert!(drawn.shows("to/the-end"), "{}", drawn.text());
    // The field with the focus is marked.
    assert!(drawn.shows("› Link"), "{}", drawn.text());

    let wrong = Description::new("Add a link")
        .field(Field::text("link", "Link").message("That is not a link, so it cannot be added."));
    let drawn = draw(&wrong, &input, 30, 10)?;
    let value = drawn.row_of("Link").ok_or("no label")?;
    let message = drawn.row_of("That is not a link").ok_or("no message")?;
    assert_eq!(message, value + 2);
    // The message wraps and is never cut.
    assert!(drawn.shows("cannot be added."), "{}", drawn.text());
    Ok(())
}

fn items(n: usize) -> Vec<Choice> {
    (0..n)
        .map(|i| Choice::new(format!("{i}"), format!("Item {i}")))
        .collect()
}

/// Whether row `Item {i}` is drawn (not `Item {i}0`: a scrollbar may follow the label).
fn shows_item(drawn: &Drawn, i: usize) -> bool {
    let label = format!("Item {i}");
    drawn.lines.iter().any(|line| {
        line.match_indices(&label).any(|(at, _)| {
            !line
                .get(at.saturating_add(label.len())..)
                .and_then(|rest| rest.chars().next())
                .is_some_and(|c| c.is_ascii_digit())
        })
    })
}

#[test]
fn a_tick_list_ranks_by_its_filter_ticks_with_space_counts_and_scrolls_inside_six_rows()
-> TestResult {
    let description = Description::new("Lists")
        .field(Field::ticks("lists", "Playlists").options(items(10)))
        .field(
            Field::list("held", "Held")
                .options(vec![Choice::new("0", "Song A"), Choice::new("1", "Song B")]),
        );
    let mut input = Input::new();

    // Six of the ten rows are drawn, with the count line under them.
    let drawn = draw(&description, &input, 40, 30)?;
    assert!(
        shows_item(&drawn, 5) && !shows_item(&drawn, 6),
        "{}",
        drawn.text()
    );
    assert!(drawn.shows("0 of 10 ticked"));
    assert!(drawn.shows("type to filter"));

    // Typing filters; Space ticks the best match.
    assert_eq!(
        update(&description, &mut input, press(KeyCode::Char('7'))),
        Reaction::Handled
    );
    assert_eq!(input.filter("lists"), "7");
    assert_eq!(
        update(&description, &mut input, press(KeyCode::Char(' '))),
        Reaction::Changed("lists")
    );
    assert_eq!(input.ticked("lists"), vec!["7"]);
    let drawn = draw(&description, &input, 40, 30)?;
    assert!(drawn.shows("1 of 10 ticked"), "{}", drawn.text());
    assert!(drawn.shows("[x] Item 7"), "{}", drawn.text());
    assert!(!shows_item(&drawn, 5));

    // Unticking with Space again; Down walks past the sixth row and the list scrolls.
    let _ = update(&description, &mut input, press(KeyCode::Esc));
    assert_eq!(input.filter("lists"), "");
    for _ in 0..6 {
        assert_eq!(
            update(&description, &mut input, press(KeyCode::Down)),
            Reaction::Handled
        );
    }
    let drawn = draw(&description, &input, 40, 30)?;
    assert!(
        shows_item(&drawn, 6) && !shows_item(&drawn, 0),
        "{}",
        drawn.text()
    );
    assert!(drawn.shows("1 of 10 ticked"));

    // A plain list activates the row under the highlight instead of ticking it.
    input.set_focus(Focus::Field("held"));
    let _ = update(&description, &mut input, press(KeyCode::Down));
    assert_eq!(
        update(&description, &mut input, press(KeyCode::Enter)),
        Reaction::Activated {
            field: "held",
            id: "1".to_owned()
        }
    );
    Ok(())
}

#[test]
fn a_dropdown_opens_then_chooses_a_radio_group_shows_every_option_and_a_toggle_flips() -> TestResult
{
    let description = Description::new("Choices")
        .field(Field::dropdown("device", "Device").options(vec![
            Choice::new("a", "Alpha"),
            Choice::new("b", "Beta"),
            Choice::new("c", "Gamma"),
        ]))
        .field(
            Field::radio("format", "Format")
                .options(vec![Choice::new("mp3", "MP3"), Choice::new("m4a", "M4A")]),
        )
        .field(Field::toggle("keep", "Keep covers"));
    let mut input = Input::new();

    // Closed, the dropdown shows only its value; the radio group shows every option.
    let drawn = draw(&description, &input, 40, 20)?;
    assert!(drawn.shows("Device  choose… ▾"), "{}", drawn.text());
    assert!(!drawn.shows("Gamma"));
    assert!(
        drawn.shows("( ) MP3") && drawn.shows("( ) M4A"),
        "{}",
        drawn.text()
    );
    assert!(drawn.shows("Keep covers  [off]"));

    // Enter opens it, Down moves, Enter chooses and closes.
    assert_eq!(
        update(&description, &mut input, press(KeyCode::Enter)),
        Reaction::Handled
    );
    let drawn = draw(&description, &input, 40, 20)?;
    assert!(
        drawn.shows("Alpha") && drawn.shows("Gamma"),
        "{}",
        drawn.text()
    );
    let _ = update(&description, &mut input, press(KeyCode::Down));
    assert_eq!(
        update(&description, &mut input, press(KeyCode::Enter)),
        Reaction::Changed("device")
    );
    assert_eq!(input.chosen("device"), Some("b"));
    let drawn = draw(&description, &input, 40, 20)?;
    assert!(
        drawn.shows("Device  Beta ▾") && !drawn.shows("Gamma"),
        "{}",
        drawn.text()
    );

    // Space opens it too, and Esc closes it without leaving the form.
    assert_eq!(
        update(&description, &mut input, press(KeyCode::Char(' '))),
        Reaction::Handled
    );
    assert!(draw(&description, &input, 40, 20)?.shows("Gamma"));
    assert_eq!(
        update(&description, &mut input, press(KeyCode::Esc)),
        Reaction::Handled
    );
    assert!(!draw(&description, &input, 40, 20)?.shows("Gamma"));

    // In the radio group the first arrow chooses the first option, the next moves on.
    input.set_focus(Focus::Field("format"));
    assert_eq!(
        update(&description, &mut input, press(KeyCode::Down)),
        Reaction::Changed("format")
    );
    assert_eq!(input.chosen("format"), Some("mp3"));
    let _ = update(&description, &mut input, press(KeyCode::Down));
    assert_eq!(input.chosen("format"), Some("m4a"));
    assert!(draw(&description, &input, 40, 20)?.shows("(•) M4A"));

    // Space flips the toggle.
    input.set_focus(Focus::Field("keep"));
    assert_eq!(
        update(&description, &mut input, press(KeyCode::Char(' '))),
        Reaction::Changed("keep")
    );
    assert!(input.flag("keep"));
    assert!(draw(&description, &input, 40, 20)?.shows("Keep covers  [on]"));
    Ok(())
}

#[test]
fn a_folder_field_browses_folders_only_and_takes_the_folder_chosen() -> TestResult {
    let dir = std::env::temp_dir().join(format!("sdl-form-browse-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("albums"))?;
    std::fs::write(dir.join("notes.txt"), "x")?;
    let description = Description::new("Convert").field(Field::folder("dest", "Destination"));
    let mut input = Input::new();
    input.set_text("dest", &dir.display().to_string());

    // The field shows its text and a Browse action; Tab reaches it, Enter opens the browser.
    assert!(draw(&description, &input, 60, 12)?.shows("Browse…"));
    let _ = update(&description, &mut input, press(KeyCode::Tab));
    assert_eq!(input.focus(&description), Focus::Browse("dest"));
    assert_eq!(
        update(&description, &mut input, press(KeyCode::Enter)),
        Reaction::Handled
    );
    let open = draw(&description, &input, 60, 14)?;
    assert!(
        open.shows("albums") && !open.shows("notes.txt"),
        "{}",
        open.text()
    );
    assert!(open.shows("[ Choose this folder ]") && open.shows("[ Back ]"));

    // Esc closes it without a change.
    assert_eq!(
        update(&description, &mut input, press(KeyCode::Esc)),
        Reaction::Handled
    );
    assert_eq!(input.text("dest"), dir.display().to_string());
    assert!(!draw(&description, &input, 60, 14)?.shows("[ Back ]"));

    // Down to a folder, Right goes into it, Enter takes the folder shown.
    let _ = update(&description, &mut input, press(KeyCode::Enter));
    let _ = update(&description, &mut input, press(KeyCode::Down));
    let _ = update(&description, &mut input, press(KeyCode::Right));
    assert_eq!(
        update(&description, &mut input, press(KeyCode::Enter)),
        Reaction::Changed("dest")
    );
    assert_eq!(input.text("dest"), dir.join("albums").display().to_string());
    std::fs::remove_dir_all(&dir)?;
    Ok(())
}

#[test]
fn options_that_change_between_renders_keep_choices_and_ticks_still_offered_and_drop_the_rest()
-> TestResult {
    let letters = |ids: &[&str]| -> Vec<Choice> {
        ids.iter()
            .map(|id| Choice::new(*id, format!("Option {id}")))
            .collect()
    };
    let described = |ids: &[&str]| {
        Description::new("Changing")
            .field(Field::ticks("lists", "Lists").options(letters(ids)))
            .field(Field::dropdown("device", "Device").options(letters(ids)))
    };
    let before = described(&["a", "b", "c", "d"]);
    let mut input = Input::new();
    input.set_ticked("lists", &["b", "d"]);
    input.set_chosen("device", "d");
    assert!(draw(&before, &input, 40, 20)?.shows("2 of 4 ticked"));

    // "d" goes away: the count and the dropdown follow, and the input drops it on the next event.
    let after = described(&["a", "b", "c"]);
    let drawn = draw(&after, &input, 40, 20)?;
    assert!(drawn.shows("1 of 3 ticked"), "{}", drawn.text());
    assert!(drawn.shows("Device  choose… ▾"), "{}", drawn.text());
    let _ = update(&after, &mut input, press(KeyCode::Tab));
    assert_eq!(input.ticked("lists"), vec!["b"]);
    assert_eq!(input.chosen("device"), None);

    // It comes back as a new option: nothing remembers it was ticked or chosen.
    let back = described(&["a", "b", "c", "d"]);
    let drawn = draw(&back, &input, 40, 20)?;
    assert!(drawn.shows("1 of 4 ticked"), "{}", drawn.text());
    assert!(drawn.shows("Device  choose… ▾"));
    Ok(())
}

#[test]
fn a_click_focuses_or_activates_what_is_under_it_and_the_wheel_scrolls_the_list_under_it()
-> TestResult {
    let dir = std::env::temp_dir();
    let description = Description::new("Everything")
        .field(Field::text("name", "Name"))
        .field(Field::ticks("lists", "Playlists").options(items(10)))
        .field(
            Field::dropdown("device", "Device")
                .options(vec![Choice::new("a", "Alpha"), Choice::new("b", "Beta")]),
        )
        .field(
            Field::radio("format", "Format")
                .options(vec![Choice::new("mp3", "MP3"), Choice::new("m4a", "M4A")]),
        )
        .field(Field::toggle("keep", "Keep covers"))
        .field(Field::folder("dest", "Destination"));
    let mut input = Input::new();
    input.set_text("dest", &dir.display().to_string());
    let draw_all = |input: &Input| draw(&description, input, 60, 40);

    // A click on a field focuses it; on a tick-list row it ticks that row.
    assert_eq!(
        draw_all(&input)?.click(&description, &mut input, &Target::Field("name"))?,
        Reaction::Handled
    );
    assert_eq!(input.focus(&description), Focus::Field("name"));
    let row = Target::Row {
        field: "lists",
        index: 2,
    };
    assert_eq!(
        draw_all(&input)?.click(&description, &mut input, &row)?,
        Reaction::Changed("lists")
    );
    assert_eq!(input.ticked("lists"), vec!["2"]);
    assert_eq!(input.focus(&description), Focus::Field("lists"));

    // The wheel over the list scrolls it: Item 0 leaves the rows.
    assert!(shows_item(&draw_all(&input)?, 0));
    for _ in 0..3 {
        let _ =
            draw_all(&input)?.mouse(&description, &mut input, &row, MouseEventKind::ScrollDown)?;
    }
    let drawn = draw_all(&input)?;
    assert!(
        !shows_item(&drawn, 0) && shows_item(&drawn, 6),
        "{}",
        drawn.text()
    );

    // A click opens the dropdown, a click on its row chooses and closes it.
    assert_eq!(
        draw_all(&input)?.click(&description, &mut input, &Target::Field("device"))?,
        Reaction::Handled
    );
    let open = draw_all(&input)?;
    assert!(open.shows("Alpha") && open.shows("Beta"));
    let beta = Target::Row {
        field: "device",
        index: 1,
    };
    assert_eq!(
        open.click(&description, &mut input, &beta)?,
        Reaction::Changed("device")
    );
    assert_eq!(input.chosen("device"), Some("b"));
    assert!(!draw_all(&input)?.shows("Alpha"));

    // A radio row chooses, a toggle flips.
    let m4a = Target::Row {
        field: "format",
        index: 1,
    };
    assert_eq!(
        draw_all(&input)?.click(&description, &mut input, &m4a)?,
        Reaction::Changed("format")
    );
    assert_eq!(input.chosen("format"), Some("m4a"));
    assert_eq!(
        draw_all(&input)?.click(&description, &mut input, &Target::Field("keep"))?,
        Reaction::Changed("keep")
    );
    assert!(input.flag("keep"));

    // Browse opens the browser, whose Back closes it again.
    assert_eq!(
        draw_all(&input)?.click(&description, &mut input, &Target::Browse("dest"))?,
        Reaction::Handled
    );
    let browsing = draw_all(&input)?;
    assert!(browsing.shows("[ Back ]"));
    assert_eq!(
        browsing.click(&description, &mut input, &Target::BrowserBack)?,
        Reaction::Handled
    );
    assert!(!draw_all(&input)?.shows("[ Back ]"));

    // The buttons.
    assert_eq!(
        draw_all(&input)?.click(&description, &mut input, &Target::Primary)?,
        Reaction::Continue
    );
    assert_eq!(
        draw_all(&input)?.click(&description, &mut input, &Target::Cancel)?,
        Reaction::Cancel
    );
    Ok(())
}

#[test]
fn the_focused_button_is_drawn_filled_and_the_primary_button_reads_the_descriptions_word()
-> TestResult {
    use ratatui::buffer::Buffer;
    use ratatui::style::{Color, Style};

    let description = Description::new("Sources")
        .field(Field::text("link", "Link"))
        .primary("Apply 3 chosen");
    let style = FormStyle {
        button: Style::new().bg(Color::Magenta),
        ..FormStyle::default()
    };
    let mut input = Input::new();
    let fill_of = |input: &Input, target: &Target| -> Result<(Option<Color>, String), String> {
        let area = Rect::new(0, 0, 50, 10);
        let mut buf = Buffer::empty(area);
        let hits = render(&description, input, area, &mut buf, &style);
        let at = hits.area_of(target).ok_or("button not drawn")?;
        let cell = buf.cell((at.x, at.y)).ok_or("no cell")?;
        let text: String = (at.x..at.right())
            .filter_map(|x| buf.cell((x, at.y)).map(|cell| cell.symbol().to_owned()))
            .collect();
        Ok((cell.style().bg, text))
    };

    // With the focus in the field no button is filled; the primary one carries the word.
    let (fill, text) = fill_of(&input, &Target::Primary)?;
    assert_eq!(
        (fill, text.as_str()),
        (Some(Color::Reset), "[ Apply 3 chosen ]")
    );
    // Tab to the primary button: it is filled, Cancel is not.
    let _ = update(&description, &mut input, press(KeyCode::Tab));
    assert_eq!(input.focus(&description), Focus::Primary);
    assert_eq!(fill_of(&input, &Target::Primary)?.0, Some(Color::Magenta));
    assert_eq!(fill_of(&input, &Target::Cancel)?.0, Some(Color::Reset));
    // Tab again: the fill moves to Cancel.
    let _ = update(&description, &mut input, press(KeyCode::Tab));
    assert_eq!(fill_of(&input, &Target::Primary)?.0, Some(Color::Reset));
    let (fill, text) = fill_of(&input, &Target::Cancel)?;
    assert_eq!((fill, text.as_str()), (Some(Color::Magenta), "[ Cancel ]"));
    Ok(())
}

#[test]
fn the_wheel_over_a_field_that_is_not_a_list_leaves_the_focus_alone() -> TestResult {
    let dir = std::env::temp_dir();
    let description = Description::new("Everything")
        .field(Field::text("name", "Name"))
        .field(Field::ticks("lists", "Playlists").options(items(10)))
        .field(
            Field::radio("format", "Format")
                .options(vec![Choice::new("mp3", "MP3"), Choice::new("m4a", "M4A")]),
        )
        .field(Field::toggle("keep", "Keep covers"))
        .field(Field::folder("dest", "Destination"));
    let mut input = Input::new();
    input.set_text("dest", &dir.display().to_string());
    input.set_focus(Focus::Field("lists"));
    for target in [
        Target::Field("name"),
        Target::Field("keep"),
        Target::Field("format"),
        Target::Field("dest"),
    ] {
        for kind in [MouseEventKind::ScrollDown, MouseEventKind::ScrollUp] {
            let _ = draw(&description, &input, 60, 40)?.mouse(
                &description,
                &mut input,
                &target,
                kind,
            )?;
            assert_eq!(input.focus(&description), Focus::Field("lists"));
        }
    }
    Ok(())
}

#[test]
fn the_highlighted_row_of_a_list_has_a_lead_mark_not_only_a_background() -> TestResult {
    let description = Description::new("Lists")
        .field(Field::ticks("lists", "Playlists").options(items(3)))
        .field(
            Field::list("held", "Held")
                .options(vec![Choice::new("0", "Song A"), Choice::new("1", "Song B")]),
        );
    let mut input = Input::new();
    let drawn = draw(&description, &input, 40, 30)?;
    assert!(drawn.shows("› [ ] Item 0"), "{}", drawn.text());
    assert!(drawn.shows("  [ ] Item 1"), "{}", drawn.text());
    assert!(!drawn.shows("› [ ] Item 1"), "{}", drawn.text());
    input.set_focus(Focus::Field("held"));
    let _ = update(&description, &mut input, press(KeyCode::Down));
    let drawn = draw(&description, &input, 40, 30)?;
    assert!(drawn.shows("› Song B"), "{}", drawn.text());
    assert!(!drawn.shows("› Song A"), "{}", drawn.text());
    Ok(())
}

#[test]
fn the_title_is_left_to_the_frame_around_the_form() -> TestResult {
    let description = Description::new("Add a link").field(Field::text("link", "Link"));
    let drawn = draw(&description, &Input::new(), 40, 10)?;
    assert!(!drawn.shows("Add a link"), "{}", drawn.text());
    assert_eq!(drawn.row_of("Link"), Some(0), "{}", drawn.text());
    Ok(())
}

#[test]
fn a_disabled_button_with_the_focus_is_dim_with_the_focus_mark_and_not_filled() -> TestResult {
    use ratatui::buffer::Buffer;
    use ratatui::style::{Color, Style};

    let description = Description::new("Sources")
        .field(Field::text("link", "Link"))
        .may_continue(false);
    let style = FormStyle {
        button: Style::new().bg(Color::Magenta),
        secondary: Style::new().fg(Color::Gray),
        ..FormStyle::default()
    };
    let mut input = Input::new();
    input.set_focus(Focus::Primary);
    let area = Rect::new(0, 0, 50, 10);
    let mut buf = Buffer::empty(area);
    let hits = render(&description, &input, area, &mut buf, &style);
    let at = hits.area_of(&Target::Primary).ok_or("button not drawn")?;
    let cell = buf.cell((at.x, at.y)).ok_or("no cell")?;
    assert_ne!(cell.style().bg, Some(Color::Magenta));
    assert_eq!(cell.style().fg, Some(Color::Gray));
    let mark = buf
        .cell((at.x.saturating_sub(2), at.y))
        .map(ratatui::buffer::Cell::symbol);
    assert_eq!(mark, Some("›"));
    Ok(())
}

#[test]
fn a_description_may_give_its_lists_more_rows_and_the_form_more_width() -> TestResult {
    let description = Description::new("Lists")
        .field(Field::list("held", "Held").options(items(20)))
        .list_rows(12);
    let mut input = Input::new();
    let drawn = draw(&description, &input, 40, 40)?;
    assert!(
        shows_item(&drawn, 11) && !shows_item(&drawn, 12),
        "{}",
        drawn.text()
    );
    // Paging moves by the rows shown, and the highlight stays in view.
    let _ = update(&description, &mut input, press(KeyCode::PageDown));
    let _ = update(&description, &mut input, press(KeyCode::PageDown));
    let drawn = draw(&description, &input, 40, 40)?;
    assert!(drawn.shows("› Item 19"), "{}", drawn.text());
    // The form asks for more width on a wide terminal, never more than it is given.
    let narrow = sdl_form::size(&description, &input, 60).width;
    let wide = sdl_form::size(&description, &input, 150).width;
    assert!(narrow <= 60 && wide > 64 && wide <= 150, "{narrow} {wide}");
    Ok(())
}

#[test]
fn fitting_shares_the_rows_to_spare_between_the_lists() {
    let description = Description::new("Lists")
        .field(Field::ticks("a", "A").options(items(40)))
        .field(Field::list("b", "B").options(items(40)));
    let input = Input::new();
    let before = sdl_form::size(&description, &input, 60).height;
    // Ten rows to spare: five more each.
    let fitted = sdl_form::fit_lists(
        description.clone(),
        &input,
        ratatui::layout::Size::new(60, before + 10),
    );
    assert_eq!(fitted.list_rows, sdl_form::LIST_ROWS + 5);
    // No room to spare: as it was.
    let fitted = sdl_form::fit_lists(description, &input, ratatui::layout::Size::new(60, 10));
    assert_eq!(fitted.list_rows, sdl_form::LIST_ROWS);
}
