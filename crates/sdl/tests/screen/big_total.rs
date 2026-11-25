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
