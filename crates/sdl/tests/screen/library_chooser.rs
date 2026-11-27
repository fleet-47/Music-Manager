use crossterm::event::KeyCode;
use sdl::app::Cmd;
use sdl_core::{Command, LibraryId, LibrarySummary, State};

use crate::Test;
use crate::support::{app_with, draw, press, row_of, shows};

fn state() -> State {
    State {
        chosen: LibraryId::Own,
        libraries: vec![
            LibrarySummary {
                id: LibraryId::Own,
                name: "Me".to_owned(),
                songs: 2_053,
                reachable: true,
            },
            LibrarySummary {
                id: LibraryId::Other("Sam".to_owned()),
                name: "Sam".to_owned(),
                songs: 120,
                reachable: true,
            },
        ]
        .into(),
        ..State::default()
    }
}

fn typed(app: &mut sdl::app::App, text: &str) {
    for c in text.chars() {
        let _ = press(app, KeyCode::Char(c));
    }
}

#[test]
fn the_library_chooser_lists_libraries_sends_the_choice_and_refuses_a_name_in_use() -> Test {
    let mut app = app_with(120, 30, state());
    // `l` opens it: each library with its total, the chosen one marked, and a way to make one.
    let _ = press(&mut app, KeyCode::Char('l'));
    let lines = draw(&mut app)?;
    for text in [
        "(•) Me",
        "2,053 songs",
        "( ) Sam",
        "120 songs",
        "( ) New library…",
    ] {
        assert!(shows(&lines, text), "{text}: {lines:#?}");
    }
    // Choosing another sends the choice.
    let _ = press(&mut app, KeyCode::Down);
    assert_eq!(
        press(&mut app, KeyCode::Enter),
        vec![Cmd::Send(Command::ChooseLibrary(LibraryId::Other(
            "Sam".to_owned()
        )))]
    );
    assert!(!shows(&draw(&mut app)?, "New library…"));

    // Enter on the Library card opens it too. A new library takes a name; one the state already
    // has is refused under the field.
    let _ = press(&mut app, KeyCode::Right);
    let _ = press(&mut app, KeyCode::Enter);
    let _ = press(&mut app, KeyCode::Down);
    let _ = press(&mut app, KeyCode::Down);
    let _ = press(&mut app, KeyCode::Tab);
    typed(&mut app, "sam");
    let lines = draw(&mut app)?;
    assert!(
        shows(&lines, "A library named sam already exists"),
        "{lines:#?}"
    );
    assert_eq!(press(&mut app, KeyCode::Enter), Vec::new());
    for _ in 0..3 {
        let _ = press(&mut app, KeyCode::Backspace);
    }
    typed(&mut app, "Jo");
    assert_eq!(
        press(&mut app, KeyCode::Enter),
        vec![Cmd::Send(Command::MakeLibrary("Jo".to_owned()))]
    );

    // Esc closes it with nothing sent.
    let _ = press(&mut app, KeyCode::Char('l'));
    assert_eq!(press(&mut app, KeyCode::Esc), Vec::new());
    assert!(!shows(&draw(&mut app)?, "New library…"));
    Ok(())
}

#[test]
fn the_chooser_marks_a_library_whose_folder_was_not_found_and_ignores_letter_case_in_a_new_name()
-> Test {
    let mut state = state();
    state.libraries = vec![
        LibrarySummary {
            id: LibraryId::Own,
            name: "Me".to_owned(),
            songs: 2_053,
            reachable: true,
        },
        LibrarySummary {
            id: LibraryId::Other("Émile".to_owned()),
            name: "Émile".to_owned(),
            songs: 120,
            reachable: false,
        },
    ]
    .into();
    let mut app = app_with(120, 30, state);
    let _ = press(&mut app, KeyCode::Char('l'));
    let lines = draw(&mut app)?;
    let row = |name: &str| row_of(&lines, name).and_then(|at| lines.get(at));
    assert!(
        row("Émile")
            .is_some_and(|row| row.contains("120 songs") && row.contains("folder not found")),
        "{lines:#?}"
    );
    assert!(
        row("(•) Me").is_some_and(|row| row.contains("2,053 songs") && !row.contains("not found")),
        "{lines:#?}"
    );
    // A name the state has is refused whatever its letter case, also beyond ASCII.
    let _ = press(&mut app, KeyCode::Down);
    let _ = press(&mut app, KeyCode::Down);
    let _ = press(&mut app, KeyCode::Tab);
    typed(&mut app, "ÉMILE");
    let lines = draw(&mut app)?;
    assert!(
        shows(&lines, "A library named ÉMILE already exists"),
        "{lines:#?}"
    );
    assert_eq!(press(&mut app, KeyCode::Enter), Vec::new());
    Ok(())
}
