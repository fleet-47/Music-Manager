//! Each card's headline is a progress figure: the large digits are what is done, and the words
//! beside or under them say of how many. The cards carry no key rows: the footer does.

use crossterm::event::KeyCode;

use crate::Test;
use crate::support::{app_with, busy, draw, press, row_of, shows};

/// `width` characters of `row` from column `from`.
fn cut(lines: &[String], row: usize, from: usize, width: usize) -> String {
    lines[row].chars().skip(from).take(width).collect()
}

/// Whether `c` is a sextant or a wedge, the characters only a large digit draws.
fn sextant_or_wedge(c: char) -> bool {
    ('\u{1FB00}'..='\u{1FB6F}').contains(&c)
}

#[test]
fn the_large_digits_are_the_done_count_and_the_words_say_of_how_many() -> Test {
    let lines = draw(&mut app_with(120, 40, busy()))?;
    // Sources (inside columns 1 to 43): 2,053 large, then "/ 2,214 in library" on its last row.
    assert!(
        cut(&lines, 1, 1, 21).chars().any(sextant_or_wedge),
        "{lines:#?}"
    );
    assert!(
        cut(&lines, 4, 1, 42).contains("/ 2,214 in library"),
        "{lines:#?}"
    );
    // Destinations: the chosen destination's songs there, of the songs it is sent.
    assert!(
        cut(&lines, 4, 75, 43).contains("/ 2,053 on SNOWSKY"),
        "{lines:#?}"
    );
    Ok(())
}

#[test]
fn at_120_columns_the_library_total_is_large_and_its_words_have_their_own_row() -> Test {
    // The Library card has 24 columns inside: 1,802 large (21 columns) and the words under it.
    let lines = draw(&mut app_with(120, 40, busy()))?;
    for row in 1..=4 {
        assert!(
            cut(&lines, row, 47, 24).chars().any(sextant_or_wedge),
            "{row}: {lines:#?}"
        );
    }
    assert!(
        cut(&lines, 5, 47, 24).contains("/ 2,053 have genres"),
        "{lines:#?}"
    );
    Ok(())
}

#[test]
fn a_short_card_writes_the_headline_as_text() -> Test {
    let lines = draw(&mut app_with(80, 24, busy()))?;
    assert!(lines[1].contains("2,053 / 2,214 in library"), "{lines:#?}");
    assert!(shows(&lines, "1,802 / 2,053 have genres"), "{lines:#?}");
    assert!(shows(&lines, "1,792 / 2,053 on SNOWSKY"), "{lines:#?}");
    Ok(())
}

#[test]
fn the_cards_carry_no_key_rows_and_the_footer_names_the_enter_action() -> Test {
    let lines = draw(&mut app_with(160, 50, busy()))?;
    let cards = &lines[..lines.len() - 1];
    for keys in ["s pause", "ask again", "⏎ sources", "eject  "] {
        assert!(!shows(cards, keys), "{keys}: {lines:#?}");
    }
    let footer = lines.last().ok_or("no footer")?;
    assert!(footer.contains("s pause"), "{footer}");
    assert!(footer.contains("Enter sync"), "{footer}");
    let mut app = app_with(160, 50, busy());
    let _ = press(&mut app, KeyCode::Left);
    let footer = draw(&mut app)?.last().cloned().ok_or("no footer")?;
    assert!(footer.contains("Enter send"), "{footer}");
    Ok(())
}

#[test]
fn a_stacked_card_always_shows_the_line_the_keyboard_is_on() -> Test {
    let mut app = app_with(80, 24, busy());
    let lines = draw(&mut app)?;
    let snowsky = row_of(&lines, "› ● SNOWSKY").ok_or(format!("{lines:#?}"))?;
    assert!(lines[snowsky].contains("⧗ 261"), "{lines:#?}");
    // Moving the keyboard shows the other line in its place.
    let _ = press(&mut app, KeyCode::Left);
    let _ = press(&mut app, KeyCode::Down);
    let lines = draw(&mut app)?;
    assert!(shows(&lines, "› ▸ Music-converted"), "{lines:#?}");
    Ok(())
}
