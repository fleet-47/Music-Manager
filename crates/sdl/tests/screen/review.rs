use std::time::{Duration, Instant};

use crossterm::event::KeyCode;
use sdl::app::{Cmd, Msg};
use sdl_core::{
    Candidate, Command, HeldSong, ReviewChoice, SongId, SongList, SongSource, Source, SourceId,
    SourceKind, SourceLine, SourcesCard, State, WantedSong,
};

use crate::Test;
use crate::support::{app_with, draw, press, shows};

fn wanted(title: &str, artist: &str, source: SongSource) -> WantedSong {
    WantedSong {
        source,
        title: title.to_owned(),
        artists: vec![artist.to_owned()],
        album: Some("Album".to_owned()),
        album_artist: None,
        track_number: None,
        disc_number: None,
        date: None,
        isrc: None,
        duration: Some(Duration::from_secs(214)),
        cover_url: None,
    }
}

fn candidate(id: &str, title: &str, secs: u64) -> Candidate {
    Candidate {
        video_id: id.to_owned(),
        title: title.to_owned(),
        artists: vec!["Artist".to_owned()],
        album: Some("Album".to_owned()),
        duration: Some(Duration::from_secs(secs)),
    }
}

fn held(id: &str, song: WantedSong, kind: SourceKind) -> HeldSong {
    HeldSong {
        id: SongId(id.to_owned()),
        song,
        sources: vec![Source {
            id: SourceId("gym".to_owned()),
            kind,
            name: "Gym".to_owned(),
            address: None,
        }],
        candidates: vec![
            candidate("v1", "Wanted Song", 214),
            candidate("v2", "Wanted Song (Live)", 290),
        ],
        reason: "No candidate was close enough".to_owned(),
    }
}

fn review(songs: Vec<HeldSong>) -> State {
    State {
        songs_open: Some(SongList::Review(songs.into())),
        ..State::default()
    }
}

#[test]
fn review_lists_held_songs_shows_choices_and_sends_what_was_chosen() -> Test {
    let spotify = held(
        "s1",
        wanted(
            "Wanted Song",
            "Artist",
            SongSource::Spotify {
                track_id: "t1".to_owned(),
            },
        ),
        SourceKind::SpotifyPlaylist,
    );
    let link = held(
        "l1",
        wanted(
            "Linked Song",
            "Someone",
            SongSource::Link {
                item_url: "https://example.com/x".to_owned(),
                video_id: String::new(),
            },
        ),
        SourceKind::SingleLinks,
    );
    // `r` asks for Review; with a source line chosen it asks for that source's songs.
    let mut app = app_with(120, 40, State::default());
    assert_eq!(
        press(&mut app, KeyCode::Char('r')),
        vec![Cmd::Send(Command::OpenReview(None))]
    );
    let state = State {
        sources: SourcesCard {
            lines: vec![SourceLine {
                id: SourceId("gym".to_owned()),
                kind: SourceKind::SpotifyPlaylist,
                name: "Gym".to_owned(),
                counts: sdl_core::SourceCounts::default(),
                last_sync: None,
                being_listed: false,
                listed: None,
            }]
            .into(),
            ..SourcesCard::default()
        },
        ..State::default()
    };
    let mut app = app_with(120, 40, state);
    let _ = press(&mut app, KeyCode::Down);
    assert_eq!(
        press(&mut app, KeyCode::Char('r')),
        vec![Cmd::Send(Command::OpenReview(Some(SourceId(
            "gym".to_owned()
        ))))]
    );
    // Closing it sends close.
    assert_eq!(
        press(&mut app, KeyCode::Esc),
        vec![Cmd::Send(Command::CloseReview)]
    );

    // The songs the state then holds are listed.
    let mut app = app_with(120, 40, State::default());
    let _ = press(&mut app, KeyCode::Char('r'));
    let _ = app.update(
        Msg::State(Box::new(review(vec![spotify.clone(), link]))),
        Instant::now(),
    );
    let lines = draw(&mut app)?;
    assert!(
        shows(&lines, "Wanted Song") && shows(&lines, "Linked Song"),
        "{lines:#?}"
    );

    // Enter on a song shows what was wanted, and the choices: each candidate, then the fixed ones.
    let _ = press(&mut app, KeyCode::Enter);
    let lines = draw(&mut app)?;
    for text in [
        "Wanted Song · Artist · Album · 3:34",
        "Wanted Song (Live) · Artist · Album · 4:50",
        "Paste a link",
        "Leave for later",
        "Never download",
        "No candidate was close enough",
    ] {
        assert!(shows(&lines, text), "{text}: {lines:#?}");
    }
    // The link's own audio is for songs that came from a link.
    assert!(!shows(&lines, "own audio"), "{lines:#?}");

    // `o` opens the focused candidate in the browser. Choose the second one.
    let _ = press(&mut app, KeyCode::Down);
    let _ = press(&mut app, KeyCode::Down);
    assert_eq!(
        press(&mut app, KeyCode::Char('o')),
        vec![Cmd::Open("https://music.youtube.com/watch?v=v2".to_owned())]
    );
    // Done records it; the list says so, and Apply sends it.
    let _ = press(&mut app, KeyCode::Tab);
    let _ = press(&mut app, KeyCode::Enter);
    let lines = draw(&mut app)?;
    assert!(shows(&lines, "→ Wanted Song (Live)"), "{lines:#?}");
    assert!(shows(&lines, "Apply 1 chosen"), "{lines:#?}");
    let _ = press(&mut app, KeyCode::Tab);
    assert_eq!(
        press(&mut app, KeyCode::Enter),
        vec![Cmd::Send(Command::ApplyReview(vec![(
            SongId("s1".to_owned()),
            ReviewChoice::Candidate(candidate("v2", "Wanted Song (Live)", 290)),
        )]))]
    );
    Ok(())
}

fn three() -> State {
    let song = |id: &str, title: &str| {
        held(
            id,
            wanted(
                title,
                "Artist",
                SongSource::Spotify {
                    track_id: id.to_owned(),
                },
            ),
            SourceKind::SpotifyPlaylist,
        )
    };
    review(vec![
        song("a", "First"),
        song("b", "Second"),
        song("c", "Third"),
    ])
}

#[test]
fn in_a_songs_detail_one_key_picks_and_moves_to_the_next_held_song() -> Test {
    let mut app = app_with(120, 40, State::default());
    let _ = press(&mut app, KeyCode::Char('r'));
    let _ = app.update(Msg::State(Box::new(three())), Instant::now());
    // Enter on the first song, then `2` picks its second candidate and shows the next song.
    let _ = press(&mut app, KeyCode::Enter);
    assert_eq!(press(&mut app, KeyCode::Char('2')), Vec::new());
    let lines = draw(&mut app)?;
    assert!(shows(&lines, "Wanted: Second"), "{lines:#?}");
    // `n` never, then `l` later on the last song goes back to the list.
    let _ = press(&mut app, KeyCode::Char('n'));
    assert!(shows(&draw(&mut app)?, "Wanted: Third"));
    let _ = press(&mut app, KeyCode::Char('l'));
    let lines = draw(&mut app)?;
    assert!(shows(&lines, "Apply 2 chosen"), "{lines:#?}");
    assert!(shows(&lines, "→ Wanted Song (Live)"), "{lines:#?}");
    assert!(shows(&lines, "→ never"), "{lines:#?}");
    Ok(())
}

#[test]
fn esc_with_choices_made_asks_whether_to_apply_them() -> Test {
    let start = || -> Result<sdl::app::App, Box<dyn std::error::Error>> {
        let mut app = app_with(120, 40, State::default());
        let _ = press(&mut app, KeyCode::Char('r'));
        let _ = app.update(Msg::State(Box::new(three())), Instant::now());
        let _ = press(&mut app, KeyCode::Enter);
        let _ = press(&mut app, KeyCode::Char('1'));
        let _ = press(&mut app, KeyCode::Esc);
        // Back in the list: Esc asks, with Apply focused.
        assert_eq!(press(&mut app, KeyCode::Esc), Vec::new());
        Ok(app)
    };
    let mut app = start()?;
    let lines = draw(&mut app)?;
    assert!(shows(&lines, "Apply 1 choice?"), "{lines:#?}");
    assert!(
        shows(&lines, "[y] Apply") && shows(&lines, "[n] Discard"),
        "{lines:#?}"
    );
    // Enter applies.
    assert_eq!(
        press(&mut app, KeyCode::Enter),
        vec![Cmd::Send(Command::ApplyReview(vec![(
            SongId("a".to_owned()),
            ReviewChoice::Candidate(candidate("v1", "Wanted Song", 214)),
        )]))]
    );
    // `n` discards.
    let mut app = start()?;
    assert_eq!(
        press(&mut app, KeyCode::Char('n')),
        vec![Cmd::Send(Command::CloseReview)]
    );
    // Esc goes back to the list with nothing lost.
    let mut app = start()?;
    assert_eq!(press(&mut app, KeyCode::Esc), Vec::new());
    assert!(shows(&draw(&mut app)?, "Apply 1 chosen"));
    Ok(())
}
