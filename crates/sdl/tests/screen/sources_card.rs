use sdl_core::{SourceCounts, SourcesCard, State};

use crate::Test;
use crate::support::{app_with, draw, shows};

#[test]
fn the_chosen_sources_card_shows_its_headline_and_its_four_states() -> Test {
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
    let lines = draw(&mut app_with(120, 17, state))?;
    // Downloaded of the songs the ticked sources name, 2,053 + 143 + 3 + 15.
    assert!(shows(&lines, "2,053 / 2,214 in library"), "{lines:#?}");
    // The chosen card adds the word beside each glyph.
    for state in [
        "✓ 2,053 downloaded",
        "⚑ 143 held",
        "✗ 3 failed",
        "⧗ 15 queued",
    ] {
        assert!(shows(&lines, state), "{state}: {lines:#?}");
    }
    Ok(())
}
