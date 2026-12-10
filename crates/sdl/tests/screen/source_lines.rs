use sdl_core::{SourceCounts, SourceId, SourceKind, SourceLine, SourcesCard, State};

use crate::Test;
use crate::support::{app_with, draw, row_of};

fn line(kind: SourceKind, name: &str, counts: SourceCounts) -> SourceLine {
    SourceLine {
        id: SourceId(name.to_owned()),
        kind,
        name: name.to_owned(),
        counts,
        last_sync: None,
        being_listed: false,
        listed: None,
    }
}

fn counts(downloaded: u64, held: u64, failed: u64, queued: u64) -> SourceCounts {
    SourceCounts {
        downloaded,
        held,
        failed,
        queued,
    }
}

#[test]
fn each_source_has_a_line_with_glyph_name_total_bar_and_its_trailing_mark() -> Test {
    let state = State {
        sources: SourcesCard {
            lines: vec![
                line(SourceKind::Liked, "Liked Songs", counts(1_000, 131, 0, 986)),
                line(
                    SourceKind::SpotifyPlaylist,
                    "Road trip",
                    counts(31, 0, 0, 0),
                ),
                line(
                    SourceKind::LinkPlaylist,
                    "Synthwave mix",
                    counts(10, 2, 0, 2),
                ),
                line(SourceKind::SingleLinks, "Links", counts(2, 0, 0, 2)),
                line(SourceKind::Player, "SNOWSKY", counts(0, 0, 0, 12)),
            ]
            .into(),
            ..SourcesCard::default()
        },
        ..State::default()
    };
    let lines = draw(&mut app_with(120, 24, state))?;
    let row = |name: &str| -> Result<&String, String> {
        row_of(&lines, name)
            .and_then(|at| lines.get(at))
            .ok_or_else(|| format!("no row for {name}: {lines:#?}"))
    };
    let sources_part = |row: &String| row.chars().take(46).collect::<String>();
    // The kind glyph, the name, the total, a bar, and the held count as the trailing mark.
    let liked = sources_part(row("Liked Songs")?);
    assert!(liked.contains("♥ Liked Songs"), "{liked}");
    assert!(liked.contains("2,117"), "{liked}");
    assert!(liked.contains('█') && liked.contains('░'), "{liked}");
    assert!(liked.contains("⚑ 131"), "{liked}");
    // Every kind has its own glyph.
    assert!(sources_part(row("Road trip")?).contains('≣'));
    assert!(sources_part(row("Synthwave mix")?).contains('▶'));
    assert!(sources_part(row("Links")?).contains('↗'));
    assert!(sources_part(row("SNOWSKY")?).contains('⇤'));
    // All songs downloaded: the done mark, and no held count.
    let road = sources_part(row("Road trip")?);
    assert!(road.contains('✓') && !road.contains('⚑'), "{road}");
    // Held songs: the count wins over the done mark.
    assert!(sources_part(row("Synthwave mix")?).contains("⚑ 2"));
    // Neither: no mark at all.
    let single = sources_part(row("Links")?);
    assert!(!single.contains('✓') && !single.contains('⚑'), "{single}");
    Ok(())
}
