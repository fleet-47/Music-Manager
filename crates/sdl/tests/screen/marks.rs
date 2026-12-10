use sdl_core::{
    Destination, DestinationId, DestinationKind, DestinationLine, DestinationsCard, LibraryCard,
    SongSource, SourceCounts, SourceId, SourceKind, SourceLine, SourcesCard, State, WantedSong,
};

use crate::Test;
use crate::support::{app_with, columns_of, draw, shows};

fn song(title: &str, artist: &str) -> WantedSong {
    WantedSong {
        source: SongSource::Spotify {
            track_id: title.to_owned(),
        },
        title: title.to_owned(),
        artists: vec![artist.to_owned()],
        album: None,
        album_artist: None,
        track_number: None,
        disc_number: None,
        date: None,
        isrc: None,
        duration: None,
        cover_url: None,
    }
}

fn player(name: &str) -> DestinationLine {
    DestinationLine {
        destination: Destination {
            id: DestinationId(name.to_owned()),
            kind: DestinationKind::Player,
            name: name.to_owned(),
        },
        plugged_in: true,
        choice: sdl_core::DestinationChoice::default(),
        other_library: None,
        songs_in_selection: 0,
        songs_there: 0,
        free_bytes: None,
        size_bytes: None,
        last_sync: None,
        last_scan: None,
    }
}

fn is_spinner(text: &str) -> bool {
    text.chars().all(|c| ('\u{2800}'..='\u{28ff}').contains(&c)) && !text.is_empty()
}

#[test]
fn borders_carry_their_marks_and_the_sources_card_names_what_is_in_hand() -> Test {
    let state = State {
        sources: SourcesCard {
            counts: SourceCounts {
                held: 143,
                queued: 5,
                ..SourceCounts::default()
            },
            in_hand: vec![song("Judy Is a Punk", "Ramones"), song("Tadow", "Masego")],
            ..SourcesCard::default()
        },
        library: LibraryCard {
            in_hand: Some(song("Bad, Bad Leroy Brown", "Jim Croce")),
            ..LibraryCard::default()
        },
        destinations: DestinationsCard {
            lines: vec![player("SNOWSKY")].into(),
            waiting_for_genre: 49,
            sync_out_running: false,
            sync_out: None,
            finished: sdl_core::Finished::default(),
        },
        ..State::default()
    };
    let lines = draw(&mut app_with(120, 17, state.clone()))?;
    let top: Vec<char> = lines[0].chars().collect();
    let part = |from: usize, to: usize| top[from..to].iter().collect::<String>();
    // Sources: the spinner with how many download, and the held count; Library: the still note
    // glyph and "genres" (it changes once per song, so it does not spin); Destinations: the
    // player. Songs waiting for a genre are said in the Destinations form's plan, not here.
    assert!(part(0, 45).contains("⚑ 143"), "{}", lines[0]);
    let downloading = columns_of(&lines, 0, " 2 downloading");
    let at = *downloading.first().ok_or("no downloading mark")?;
    assert!(is_spinner(&part(at - 1, at)), "{}", lines[0]);
    assert!(part(46, 72).contains("♪ genres"), "{}", lines[0]);
    assert!(part(75, 120).contains("● SNOWSKY"), "{}", lines[0]);
    assert!(!part(75, 120).contains("genres"), "{}", lines[0]);
    // In hand: the songs downloading.
    assert!(shows(&lines, "♪ Judy Is a Punk · Ramones"), "{lines:#?}");
    assert!(shows(&lines, "♪ Tadow · Masego"), "{lines:#?}");
    // Nothing in hand and a source being listed.
    let listing = State {
        sources: SourcesCard {
            lines: vec![SourceLine {
                id: SourceId("gym".into()),
                kind: SourceKind::SpotifyPlaylist,
                name: "Gym".into(),
                counts: SourceCounts::default(),
                last_sync: None,
                being_listed: true,
                listed: None,
            }]
            .into(),
            ..SourcesCard::default()
        },
        ..State::default()
    };
    let lines = draw(&mut app_with(120, 17, listing))?;
    assert!(shows(&lines, "Listing Gym"), "{lines:#?}");
    // Quiet: none of the marks.
    let lines = draw(&mut app_with(120, 17, State::default()))?;
    assert!(
        !lines[0].contains("genres") && !lines[0].contains('⚑'),
        "{}",
        lines[0]
    );
    assert!(
        !lines[0].contains('●') && !lines[0].contains('⧗'),
        "{}",
        lines[0]
    );
    Ok(())
}
