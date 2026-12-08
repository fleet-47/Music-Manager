use sdl_core::{SourceCounts, SourcesCard, State};

use crate::Test;
use crate::support::{app_with, draw, shows};

fn state() -> State {
    State {
        sources: SourcesCard {
            counts: SourceCounts {
                downloaded: 2_053,
                held: 143,
                failed: 3,
                queued: 15,
            },
            ..SourcesCard::default()
        },
        ..State::default()
    }
}

#[test]
fn the_total_is_drawn_large_when_a_card_has_sixteen_rows_inside_and_in_bold_text_below() -> Test {
    // 18 rows above the footer: a card is 18 rows, 16 inside. The total is large, so its digits
    // are not plain text; the states are still words.
    let lines = draw(&mut app_with(120, 19, state()))?;
    assert!(!shows(&lines, "2,214 songs"), "{lines:#?}");
    assert!(shows(&lines, "✓ 2,053 downloaded"), "{lines:#?}");
    // One row less inside: bold text.
    let lines = draw(&mut app_with(120, 18, state()))?;
    assert!(shows(&lines, "2,214 songs"), "{lines:#?}");
    Ok(())
}

#[test]
fn the_large_total_is_three_rows_of_line_drawn_digits_with_no_block_pixels() -> Test {
    // 2,214 in heavy box-drawing digits, a column between each, the comma's tail under the
    // baseline and the word on the last row. No quarter or half block of a pixel font is drawn.
    let lines = draw(&mut app_with(120, 19, state()))?;
    let sources = |row: usize| -> String { lines[row].chars().skip(1).take(26).collect() };
    assert_eq!(sources(1), "╺━┓   ╺━┓ ╺┓  ╻ ╻         ", "{lines:#?}");
    assert_eq!(sources(2), "┏━┛   ┏━┛  ┃  ┗━┫         ", "{lines:#?}");
    assert_eq!(sources(3), "┗━╸ ╻ ┗━╸ ╺┻╸   ╹ songs   ", "{lines:#?}");
    // The states follow straight under the digits.
    assert!(lines[4].contains("✓ 2,053 downloaded"), "{lines:#?}");
    let pixels = "▘▝▖▗▚▞▙▛▜▟▀▄▌▐";
    assert!(
        !lines
            .iter()
            .any(|line| line.chars().any(|c| pixels.contains(c))),
        "{lines:#?}"
    );
    Ok(())
}

#[test]
fn every_digit_has_its_own_shape() -> Test {
    // A total holding every digit: each is drawn, and no two look the same.
    let state = State {
        sources: SourcesCard {
            counts: SourceCounts {
                downloaded: 1_234_567_890,
                ..SourceCounts::default()
            },
            ..SourcesCard::default()
        },
        ..State::default()
    };
    let lines = draw(&mut app_with(160, 19, state))?;
    let digit = |at: usize| -> String {
        (1..=3)
            .map(|row| lines[row].chars().skip(1 + at).take(3).collect::<String>())
            .collect::<Vec<_>>()
            .join("/")
    };
    // 1,234,567,890: a digit is three columns and a gap; a comma is one column and a gap.
    let starts = [0, 6, 10, 14, 20, 24, 28, 34, 38, 42];
    let shapes: Vec<String> = starts.iter().map(|at| digit(*at)).collect();
    for (at, shape) in shapes.iter().enumerate() {
        assert!(
            shape.chars().any(|c| "━┃┏┓┗┛┣┫┻╸╺╹╻".contains(c)),
            "{at}: {shape} {lines:#?}"
        );
        assert_eq!(
            shapes.iter().filter(|other| *other == shape).count(),
            1,
            "{shape} {lines:#?}"
        );
    }
    Ok(())
}
