use sdl::view::bar::cells;

#[test]
fn every_part_gets_a_cell_the_rest_is_unfilled_and_full_parts_fill_the_bar() {
    // Worked example: parts of 301, 97, 11 and 3 out of 2,117, in 40 cells.
    let parts = cells(&[301, 97, 11, 3], 2_117, 40);
    assert_eq!(parts.len(), 4);
    assert!(parts.iter().all(|cell| *cell >= 1), "{parts:?}");
    let filled: usize = parts.iter().sum();
    assert!(filled < 40, "the unfilled rest stays: {parts:?}");
    assert!(
        parts.first() > parts.get(1),
        "bigger parts get more: {parts:?}"
    );
    // Parts that fill the total fill the bar.
    let full = cells(&[1_958, 49, 46], 2_053, 40);
    assert_eq!(full.iter().sum::<usize>(), 40, "{full:?}");
    assert!(full.iter().all(|cell| *cell >= 1), "{full:?}");
}
