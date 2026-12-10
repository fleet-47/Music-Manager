use sdl_core::{LibraryCard, LibraryGenres, SourceCounts, SourcesCard, State};

use crate::Test;
use crate::support::{app_with, draw, shows};

fn state() -> State {
    state_of(2_053, 143, 3, 15)
}

fn state_of(downloaded: u64, held: u64, failed: u64, queued: u64) -> State {
    State {
        library: LibraryCard {
            genres: LibraryGenres {
                has: 5,
                ..LibraryGenres::default()
            },
            ..LibraryCard::default()
        },
        sources: SourcesCard {
            counts: SourceCounts {
                downloaded,
                held,
                failed,
                queued,
            },
            ..SourcesCard::default()
        },
        ..State::default()
    }
}

/// Whether `c` may draw a large digit: space, the half and full blocks, a sextant or a smooth
/// wedge (Symbols for Legacy Computing, U+1FB00 to U+1FB6F).
fn digit_cell(c: char) -> bool {
    c == ' ' || "▌▐█".contains(c) || ('\u{1FB00}'..='\u{1FB6F}').contains(&c)
}

/// Whether `c` is a sextant or a wedge, the characters only a large digit draws.
fn sextant_or_wedge(c: char) -> bool {
    ('\u{1FB00}'..='\u{1FB6F}').contains(&c)
}

/// `width` characters of `row` from column `from`.
fn cut(lines: &[String], row: usize, from: usize, width: usize) -> String {
    lines[row].chars().skip(from).take(width).collect()
}

#[test]
fn the_headline_is_drawn_large_when_a_card_has_sixteen_rows_inside_and_as_text_below() -> Test {
    // 18 rows above the footer: a card is 18 rows, 16 inside. The done count is large, so the
    // headline is not plain text; the states are still words.
    let lines = draw(&mut app_with(120, 19, state()))?;
    assert!(!shows(&lines, "2,053 / 2,214 in library"), "{lines:#?}");
    assert!(shows(&lines, "✓ 2,053 downloaded"), "{lines:#?}");
    // One row less inside: text, the number bold.
    let lines = draw(&mut app_with(120, 18, state()))?;
    assert!(shows(&lines, "2,053 / 2,214 in library"), "{lines:#?}");
    Ok(())
}

#[test]
fn the_large_done_count_is_four_rows_of_sextants_and_wedges_with_no_line_drawing() -> Test {
    // 2,053: digits five columns wide, the comma one, no column added between them; four rows,
    // the words on the last row and the states straight under the digits.
    let lines = draw(&mut app_with(120, 19, state()))?;
    let wide = 5 + 1 + 5 + 5 + 5;
    for row in 1..=4 {
        let digits = cut(&lines, row, 1, wide);
        assert!(digits.chars().all(digit_cell), "{row}: {digits} {lines:#?}");
        assert!(
            digits.chars().any(sextant_or_wedge),
            "{row}: {digits} {lines:#?}"
        );
        // No box-drawing line and no quadrant of a pixel font.
        assert!(
            !digits
                .chars()
                .any(|c| ('\u{2500}'..='\u{257F}').contains(&c) || "▘▝▖▗▚▞▙▛▜▟▀▄".contains(c)),
            "{row}: {digits} {lines:#?}"
        );
    }
    assert_eq!(
        cut(&lines, 4, 1 + wide, 19),
        " / 2,214 in library",
        "{lines:#?}"
    );
    assert!(lines[5].contains("✓ 2,053 downloaded"), "{lines:#?}");
    Ok(())
}

#[test]
fn every_digit_has_its_own_shape_and_all_are_the_same_size() -> Test {
    // A done count holding every digit: each is drawn, the same width and height, and no two
    // look the same.
    let state = state_of(1_234_567_890, 0, 0, 0);
    let lines = draw(&mut app_with(200, 19, state))?;
    let digit =
        |at: usize| -> Vec<String> { (1..=4).map(|row| cut(&lines, row, 1 + at, 5)).collect() };
    // 1,234,567,890: a digit is five columns; a comma is one.
    let starts = [0, 6, 11, 16, 22, 27, 32, 38, 43, 48];
    let shapes: Vec<Vec<String>> = starts.iter().map(|at| digit(*at)).collect();
    for (at, shape) in shapes.iter().enumerate() {
        assert!(
            shape.iter().all(|row| row.chars().all(digit_cell)),
            "{at}: {shape:?} {lines:#?}"
        );
        // Every digit reaches the top row and the bottom row: one height.
        assert!(
            shape[0].trim() != "" && shape[3].trim() != "",
            "{at}: {shape:?} {lines:#?}"
        );
        assert_eq!(
            shapes.iter().filter(|other| *other == shape).count(),
            1,
            "{shape:?} {lines:#?}"
        );
    }
    // The commas are one column, and the whole is 53 columns: the words do not fit beside it on
    // this card, so they have the row under it.
    for at in [5, 21, 37] {
        let comma: Vec<String> = (1..=4).map(|row| cut(&lines, row, 1 + at, 1)).collect();
        assert!(
            comma.iter().any(|cell| cell != " "),
            "{at}: {comma:?} {lines:#?}"
        );
    }
    assert!(
        cut(&lines, 5, 1, 30).starts_with("/ 1,234,567,890 in library"),
        "{lines:#?}"
    );
    Ok(())
}

#[test]
fn a_done_count_wider_than_its_card_is_bold_text_and_nothing_is_cut_off() -> Test {
    // 1,234,567,890 drawn large is 53 columns: the Sources card at 120 columns has 42 inside, so
    // the headline is written whole as text.
    let state = state_of(1_234_567_890, 0, 0, 0);
    let lines = draw(&mut app_with(120, 19, state))?;
    assert!(
        lines[1].contains("┃1,234,567,890 / 1,234,567,890 in library"),
        "{lines:#?}"
    );
    // The Sources card (44 columns with its border) draws no large digit; the Library card's
    // small count is still drawn large.
    assert!(
        !lines
            .iter()
            .any(|line| line.chars().take(44).any(sextant_or_wedge)),
        "{lines:#?}"
    );
    assert!(
        lines[1].chars().skip(44).any(sextant_or_wedge),
        "{lines:#?}"
    );
    Ok(())
}

#[test]
fn at_eighty_by_twenty_four_the_headline_is_text_and_an_empty_card_says_what_to_do() -> Test {
    // Stacked cards are too short for large digits.
    let lines = draw(&mut app_with(80, 24, state_of(2_053, 143, 3, 15)))?;
    let sources = [
        "┏› Sources━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━⚑ 143┓",
        "┃2,053 / 2,214 in library                                                      ┃",
        "┃✓ 2,053 downloaded  ⚑ 143 held  ✗ 3 failed  ⧗ 15 queued                       ┃",
        "┃█████████████████████████████████████████████████████████████████████████████░┃",
    ];
    assert_eq!(&lines[..4], sources, "{lines:#?}");
    // A card with nothing in it says what to do.
    let lines = draw(&mut app_with(80, 24, State::default()))?;
    assert!(
        shows(&lines, "⏎ sign in and pick lists · p paste a link"),
        "{lines:#?}"
    );
    assert!(
        shows(&lines, "Songs land here as they download"),
        "{lines:#?}"
    );
    assert!(
        shows(&lines, "Plug in a player, or ⏎ to choose a folder"),
        "{lines:#?}"
    );
    Ok(())
}
