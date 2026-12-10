use sdl_core::{LibraryCard, LibraryGenres, LibraryId, LibrarySummary, State};

use crate::Test;
use crate::support::{app_with, draw, row_of, shows};

#[test]
fn the_library_card_is_named_after_the_chosen_library_and_shows_its_songs_and_genre_states() -> Test
{
    let state = State {
        chosen: LibraryId::Own,
        libraries: vec![LibrarySummary {
            id: LibraryId::Own,
            name: "Me".to_owned(),
            songs: 2_053,
            reachable: true,
        }]
        .into(),
        library: LibraryCard {
            genres: LibraryGenres {
                has: 1_958,
                waiting: 49,
                none_found: 46,
            },
            in_hand: None,
            finished: sdl_core::Finished::default(),
            reading: false,
        },
        ..State::default()
    };
    let lines = draw(&mut app_with(120, 17, state))?;
    assert!(shows(&lines, "Library · Me ▾"), "{lines:#?}");
    // Not the chosen card: glyphs and numbers, no words.
    let states = row_of(&lines, "✓ 1,958").and_then(|at| lines.get(at));
    let states = states.ok_or("no genre states")?;
    assert!(
        states.contains("⧗ 49") && states.contains("∅ 46"),
        "{states}"
    );
    assert!(!states.contains("1,958 has"), "{states}");
    let total = lines.iter().any(|line| line.contains("1,958 / 2,053 have"));
    assert!(total, "{lines:#?}");
    Ok(())
}
