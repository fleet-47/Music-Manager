use crate::Test;
use crate::support::{blank, columns_of, row_of};

const CORNERS: [&str; 4] = ["┏", "┌", "╔", "╭"];

/// The columns the top-left corners of the cards are on, row 0.
fn card_starts(lines: &[String]) -> Vec<usize> {
    let mut starts: Vec<usize> = CORNERS
        .iter()
        .flat_map(|corner| columns_of(lines, 0, corner))
        .collect();
    starts.sort_unstable();
    starts
}

#[test]
fn three_cards_side_by_side_share_the_width_five_three_five_over_the_full_height() -> Test {
    let lines = blank(120, 30)?;
    let starts = card_starts(&lines);
    assert_eq!(starts.len(), 3, "{starts:?}");
    let (a, b, c) = (starts[0], starts[1], starts[2]);
    assert_eq!(a, 0);
    // The from-to mark sits in the two columns between cards.
    let widths = [
        b.saturating_sub(a).saturating_sub(2),
        c.saturating_sub(b).saturating_sub(2),
        120_usize.saturating_sub(c),
    ];
    assert_eq!(widths.iter().sum::<usize>().saturating_add(4), 120);
    assert_eq!(widths[0], widths[2]);
    assert!(
        widths[0]
            .saturating_mul(3)
            .abs_diff(widths[1].saturating_mul(5))
            <= 5,
        "5 : 3 : 5 but {widths:?}"
    );
    // In the order Sources, Library, Destinations.
    let names = ["Sources", "Library", "Destinations"].map(|name| columns_of(&lines, 0, name));
    assert!(names[0][0] > a && names[0][0] < b);
    assert!(names[1][0] > b && names[1][0] < c);
    assert!(names[2][0] > c);
    // The mark between each pair, in the middle of the height.
    for edge in [b, c] {
        assert!(
            columns_of(&lines, 14, "━▶").contains(&edge.saturating_sub(2)),
            "{}",
            lines[14]
        );
    }
    // Full height above the footer: the bottom borders are on row 28 of 30.
    assert!(columns_of(&lines, 28, "┗").contains(&0), "{lines:#?}");
    assert_eq!(row_of(&lines, "└"), Some(28));
    Ok(())
}
