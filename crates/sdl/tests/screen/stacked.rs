use sdl_core::{SourceCounts, SourcesCard, State};

use crate::Test;
use crate::support::{app_with, columns_of, draw};

const CORNERS: [&str; 4] = ["┏", "┌", "╔", "╭"];

/// The rows whose first column is the corner of a card.
fn card_tops(lines: &[String]) -> Vec<usize> {
    (0..lines.len())
        .filter(|row| {
            CORNERS
                .iter()
                .any(|corner| columns_of(lines, *row, corner).contains(&0))
        })
        .collect()
}

#[test]
fn a_narrow_or_short_terminal_stacks_the_cards_and_a_tiny_one_shows_a_line_per_stage() -> Test {
    // 80 columns: stacked, 29 rows above the footer less two rows for the marks, 9 rows each.
    let lines = draw(&mut app_with(80, 30, State::default()))?;
    assert_eq!(card_tops(&lines), vec![0, 10, 20], "{lines:#?}");
    for row in [9, 19] {
        assert!(lines[row].contains('▼'), "row {row}: {}", lines[row]);
    }
    // 120 columns but 14 rows above the footer: stacked too, 4 rows each.
    let lines = draw(&mut app_with(120, 15, State::default()))?;
    assert_eq!(card_tops(&lines), vec![0, 5, 10], "{lines:#?}");
    // 9 rows to share: under 4 each, so one line per stage with name, total, bar and mark.
    let state = State {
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
    };
    let lines = draw(&mut app_with(80, 12, state))?;
    assert!(card_tops(&lines).is_empty(), "{lines:#?}");
    let sources = lines
        .iter()
        .find(|line| line.contains("Sources"))
        .ok_or("no Sources line")?;
    assert!(sources.contains("2,214"), "{sources}");
    assert!(sources.contains('█') && sources.contains('░'), "{sources}");
    assert!(sources.contains("⚑ 143"), "{sources}");
    assert!(lines.iter().any(|line| line.contains("Library")));
    assert!(lines.iter().any(|line| line.contains("Destinations")));
    Ok(())
}
