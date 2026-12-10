use sdl_core::{
    SongSource, SourceCounts, SourceId, SourceKind, SourceLine, SourcesCard, State, WantedSong,
};

use crate::Test;
use crate::support::{app_with, draw, row_of, shows};

fn source(name: &str) -> SourceLine {
    SourceLine {
        id: SourceId(name.to_owned()),
        kind: SourceKind::SpotifyPlaylist,
        name: name.to_owned(),
        counts: SourceCounts {
            queued: 3,
            ..SourceCounts::default()
        },
        last_sync: None,
        being_listed: false,
        listed: None,
    }
}

fn state(names: &[&str], in_hand: Vec<WantedSong>) -> State {
    State {
        sources: SourcesCard {
            lines: names
                .iter()
                .map(|name| source(name))
                .collect::<Vec<_>>()
                .into(),
            in_hand,
            ..SourcesCard::default()
        },
        ..State::default()
    }
}

fn song() -> WantedSong {
    WantedSong {
        source: SongSource::Spotify {
            track_id: "t".to_owned(),
        },
        title: "Judy Is a Punk".to_owned(),
        artists: vec!["Ramones".to_owned()],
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

#[test]
fn a_short_card_drops_whole_parts_says_how_many_lines_are_hidden_and_wraps_long_names() -> Test {
    // 12 lines do not fit the 14 rows inside a card at 17 rows: what is in hand stays, the last
    // row of the list says how many more there are.
    let names: Vec<String> = (1..=12).map(|n| format!("List {n:02}")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let lines = draw(&mut app_with(120, 17, state(&names, vec![song()])))?;
    assert!(shows(&lines, "♪ Judy Is a Punk · Ramones"), "{lines:#?}");
    assert!(shows(&lines, "List 01"), "{lines:#?}");
    let shown = names.iter().filter(|name| shows(&lines, name)).count();
    assert!(shown < 12, "{lines:#?}");
    let hidden = 12 - shown;
    assert!(shows(&lines, &format!("… {hidden} more")), "{lines:#?}");

    // Stacked, with 7 rows in the Sources card: its border, headline, states, bar and what is
    // in hand leave one row, which shows one line alone with no row counting the rest.
    let lines = draw(&mut app_with(80, 23, state(&names, vec![song()])))?;
    assert!(shows(&lines, "♪ Judy Is a Punk"), "{lines:#?}");
    assert!(
        shows(&lines, "List 01") && !shows(&lines, "List 02") && !shows(&lines, "more"),
        "{lines:#?}"
    );
    assert!(
        shows(&lines, "0 / 0 in library") && shows(&lines, "✓ 0 downloaded"),
        "{lines:#?}"
    );
    assert!(shows(&lines, "░░░░"), "{lines:#?}");

    // A long name wraps instead of being cut off.
    let long = "A very long playlist name that cannot fit on one row of the card";
    let lines = draw(&mut app_with(120, 30, state(&[long], Vec::new())))?;
    let first = row_of(&lines, "A very long").ok_or("no first row")?;
    let last = row_of(&lines, "card").ok_or("no last row")?;
    assert!(last > first, "{lines:#?}");
    Ok(())
}
