//! A tall card uses its height: the list breathes, what is in hand is shown in full, the rate
//! graph grows. The cards carry no key rows. A short card loses nothing it showed before.

use crate::Test;
use crate::support::{app_with, busy, draw, row_of, song};

/// Columns of the Sources card at 160 columns, inside the borders.
const SOURCES: (usize, usize) = (1, 59);

fn part(row: &str, (from, to): (usize, usize)) -> String {
    row.chars()
        .skip(from)
        .take(to.saturating_sub(from))
        .collect()
}

fn rows_of(lines: &[String], card: (usize, usize)) -> Vec<String> {
    lines.iter().map(|row| part(row, card)).collect()
}

#[test]
fn a_tall_card_shows_every_song_in_hand_on_its_own_line() -> Test {
    let mut state = busy();
    state.sources.in_hand = vec![
        song("One", "A"),
        song("Two", "B"),
        song("Three", "C"),
        song("Four", "D"),
    ];
    let lines = rows_of(&draw(&mut app_with(160, 45, state))?, SOURCES);
    let first = row_of(&lines, "♪ One · A").ok_or(format!("{lines:#?}"))?;
    for (at, name) in ["♪ Two · B", "♪ Three · C", "♪ Four · D"]
        .iter()
        .enumerate()
    {
        assert_eq!(row_of(&lines, name), Some(first + at + 1), "{lines:#?}");
        assert!(lines[first + at + 1].starts_with(name), "{lines:#?}");
    }
    Ok(())
}

#[test]
fn a_tall_card_spaces_its_list_and_draws_a_taller_rate_graph() -> Test {
    let lines = rows_of(&draw(&mut app_with(160, 45, busy()))?, SOURCES);
    // A blank row between two lines of the list.
    let names = [
        "Liked Songs",
        "Road trip",
        "Synthwave mix",
        "Links",
        "SNOWSKY",
    ];
    let rows: Vec<usize> = names
        .iter()
        .map(|name| row_of(&lines, name).ok_or(format!("{name}: {lines:#?}")))
        .collect::<Result<_, _>>()?;
    for pair in rows.windows(2) {
        assert_eq!(pair[1], pair[0] + 2, "{lines:#?}");
        assert!(lines[pair[0] + 1].trim().is_empty(), "{lines:#?}");
    }
    // The graph takes several rows: rows that are nothing but graph cells.
    let graph = lines
        .iter()
        .filter(|row| {
            let cells = row.trim();
            !cells.is_empty() && cells.chars().all(|c| "▁▂▃▄▅▆▇█ ".contains(c))
        })
        .count();
    assert!(graph >= 3, "{graph}: {lines:#?}");
    Ok(())
}

#[test]
fn at_80_by_24_the_songs_in_hand_are_summed_up_on_one_row_and_nothing_is_lost() -> Test {
    let lines = draw(&mut app_with(80, 24, busy()))?;
    // Sources keeps its headline, states and bar, the row under the bar names the first song in
    // hand, how many more there are, and the rate, and the row the keys had shows a line.
    assert!(lines[1].contains("2,053 / 2,214 in library"), "{lines:#?}");
    assert!(lines[2].contains("⧗ 15 queued"), "{lines:#?}");
    assert!(lines[3].contains('█'), "{lines:#?}");
    assert!(
        lines[4].contains("♪ Judy Is a Punk · Ramones +3 more") && lines[4].contains("/min"),
        "{lines:#?}"
    );
    assert!(lines[5].contains("♥ Liked Songs"), "{lines:#?}");
    // The other cards are as they were.
    assert!(
        row_of(&lines, "♪ Psycho Killer · Talking Heads").is_some(),
        "{lines:#?}"
    );
    assert!(row_of(&lines, "22.8 GB free").is_some(), "{lines:#?}");
    Ok(())
}
