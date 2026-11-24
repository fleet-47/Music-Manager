//! The snapshot value the home screen draws (F1, F11), checked through sdl-core's public types.

use std::path::Path;

use sdl_core::{
    Destination, DestinationLine, DestinationsCard, LibraryCard, LibraryGenres, LibraryId,
    LibrarySummary, Snapshot, SourceCounts, SourceKind, SourceLine, SourcesCard,
};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn line(songs_in_selection: u64, songs_there: u64) -> DestinationLine {
    DestinationLine {
        destination: Destination::folder(Path::new("/Users/me/Music-converted")),
        plugged_in: false,
        format: None,
        songs_in_selection,
        songs_there,
        free_bytes: None,
        size_bytes: None,
        last_sync: None,
        last_scan: None,
    }
}

#[test]
fn the_sources_total_is_the_sum_of_its_four_counts() -> TestResult {
    // Worked example: the 2,117-song Liked Songs run, 2,053 + 7 + 3 + 54.
    let card = SourcesCard {
        counts: SourceCounts {
            downloaded: 2053,
            held: 7,
            failed: 3,
            queued: 54,
        },
        lines: vec![SourceLine {
            kind: SourceKind::Liked,
            name: "Liked Songs".into(),
            songs: 2117,
            downloaded: 2053,
            held: 7,
        }],
        doing: None,
    };
    let liked = card.lines.first().ok_or("no Liked Songs line")?;
    assert_eq!(card.total(), liked.songs);
    assert_eq!(card.total(), 2117);
    assert_eq!(SourcesCard::default().total(), 0);
    Ok(())
}

#[test]
fn the_library_total_is_the_songs_in_its_three_genre_states() -> TestResult {
    let card = LibraryCard {
        genres: LibraryGenres {
            has: 1900,
            waiting: 150,
            none_found: 3,
        },
        doing: Some("Fetching the genre of Halo".into()),
    };
    assert_eq!(card.total(), 2053);
    assert_eq!(card.doing.as_deref().ok_or("worker idle")?.len(), 26);
    Ok(())
}

/// A snapshot with one destination line, and what that line says is still to copy.
fn to_copy(songs_in_selection: u64, songs_there: u64) -> Result<u64, &'static str> {
    let snapshot = Snapshot {
        destinations: DestinationsCard {
            lines: vec![line(songs_in_selection, songs_there)],
            ..DestinationsCard::default()
        },
        ..Snapshot::default()
    };
    snapshot
        .destinations
        .lines
        .first()
        .map(DestinationLine::to_copy)
        .ok_or("no line")
}

#[test]
fn songs_still_to_copy_are_the_selection_less_the_songs_there() -> TestResult {
    assert_eq!(to_copy(10, 4)?, 6);
    assert_eq!(to_copy(10, 10)?, 0);
    Ok(())
}

#[test]
fn songs_still_to_copy_never_go_below_zero() -> TestResult {
    // The player holds 12 songs the selection does not name, beside the 10 it does.
    assert_eq!(to_copy(10, 12)?, 0);
    assert_eq!(to_copy(0, u64::MAX)?, 0);
    Ok(())
}

#[test]
fn a_new_snapshot_is_empty_with_the_owners_library_chosen() -> TestResult {
    let snapshot = Snapshot::default();
    assert_eq!(snapshot.chosen, LibraryId::Own);
    assert_eq!(snapshot.libraries, vec![]);
    assert_eq!(snapshot.sources.total(), 0);
    assert_eq!(snapshot.library.total(), 0);
    assert_eq!(snapshot.destinations.lines, vec![]);
    assert_eq!(snapshot.destinations.waiting_for_genre, 0);
    assert!(!snapshot.downloads_paused);
    assert_eq!(snapshot.tools.missing, vec![]);
    assert_eq!(snapshot.tools.install, None);
    assert_eq!(u64::try_from(snapshot.libraries.len())?, 0);
    Ok(())
}

#[test]
fn a_snapshot_holds_the_libraries_with_their_totals_and_the_chosen_one() -> TestResult {
    let snapshot = Snapshot {
        chosen: LibraryId::Other("Sam".into()),
        libraries: vec![
            LibrarySummary {
                id: LibraryId::Own,
                name: "Me".into(),
                songs: 2053,
            },
            LibrarySummary {
                id: LibraryId::Other("Sam".into()),
                name: "Sam".into(),
                songs: 12,
            },
        ],
        ..Snapshot::default()
    };
    let chosen = snapshot
        .libraries
        .iter()
        .find(|library| library.id == snapshot.chosen)
        .ok_or("the chosen library is not listed")?;
    assert_eq!((chosen.name.as_str(), chosen.songs), ("Sam", 12));
    Ok(())
}
