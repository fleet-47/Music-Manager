//! Popups that say what they are doing: an install that runs, a list still loading, the title
//! drawn once, footers that fit each popup, the attention list leading to Review, forms that use
//! the room they have, the eject question about an unfinished import, and syncing again with
//! one key.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use crossterm::event::KeyCode;
use sdl::app::{App, Cmd, Msg};
use sdl_core::{
    Attention, AttentionKind, Candidate, Command, Device, HeldSong, ListChoice, SignInState,
    SongId, SongList, SourceCounts, SourceId, SourceKind, SourceLine, SourcesCard, SourcesForm,
    State, Tool, ToolsStatus,
};

use crate::Test;
use crate::support::{app_with, draw, press, shows, song};

fn arrive(app: &mut App, state: State) -> Vec<Cmd> {
    app.update(Msg::State(Box::new(state)), Instant::now())
}

#[test]
fn a_tools_install_that_runs_says_so_and_i_does_nothing_meanwhile() -> Test {
    let installing = State {
        tools: ToolsStatus {
            missing: vec![Tool::YtDlp, Tool::Deno],
            install: None,
            installing: true,
        },
        ..State::default()
    };
    let mut app = app_with(120, 30, installing);
    let lines = draw(&mut app)?;
    assert!(
        shows(&lines, "Installing yt-dlp, deno with mise…"),
        "{lines:#?}"
    );
    assert!(!shows(&lines, "Press i"), "{lines:#?}");
    assert!(
        !lines.last().is_some_and(|row| row.contains("i install")),
        "{lines:#?}"
    );
    assert_eq!(press(&mut app, KeyCode::Char('i')), Vec::new());
    assert_eq!(sdl::wake::next_wake(&app), Some(Duration::from_millis(100)));
    Ok(())
}

#[test]
fn the_attention_list_and_review_say_they_are_loading_until_their_songs_arrive() -> Test {
    let mut app = app_with(120, 40, State::default());
    let _ = press(&mut app, KeyCode::Char('a'));
    let lines = draw(&mut app)?;
    assert!(shows(&lines, "Loading"), "{lines:#?}");
    assert!(!shows(&lines, "Nothing needs attention"), "{lines:#?}");
    assert_eq!(sdl::wake::next_wake(&app), Some(Duration::from_millis(100)));
    let _ = press(&mut app, KeyCode::Esc);
    let _ = press(&mut app, KeyCode::Char('r'));
    let lines = draw(&mut app)?;
    assert!(shows(&lines, "Loading"), "{lines:#?}");
    assert!(!shows(&lines, "Nothing is waiting"), "{lines:#?}");
    // Once the songs are there, an empty list says so.
    let _ = arrive(
        &mut app,
        State {
            songs_open: Some(SongList::Review(Vec::new().into())),
            ..State::default()
        },
    );
    assert!(shows(&draw(&mut app)?, "Nothing is waiting"));
    Ok(())
}

#[test]
fn a_forms_title_is_drawn_once_in_its_frame() -> Test {
    let mut app = app_with(120, 40, State::default());
    let _ = press(&mut app, KeyCode::Char('p'));
    let lines = draw(&mut app)?;
    let titles = lines
        .iter()
        .filter(|row| row.contains("Paste links "))
        .count();
    assert_eq!(titles, 1, "{lines:#?}");
    Ok(())
}

fn footer(app: &mut App) -> Result<String, Box<dyn std::error::Error>> {
    draw(app)?.last().cloned().ok_or_else(|| "no footer".into())
}

#[test]
fn the_footer_drops_moving_keys_first_and_each_popup_has_its_own() -> Test {
    // Narrow, with missing tools: `i install` stays and the arrows go.
    let missing = State {
        tools: ToolsStatus {
            missing: vec![Tool::Deno],
            install: None,
            installing: false,
        },
        ..State::default()
    };
    let mut app = app_with(80, 30, missing);
    let said = footer(&mut app)?;
    assert!(said.contains("i install"), "{said}");
    assert!(!said.contains("←→ stage"), "{said}");
    // The Sources form ticks with Space.
    let mut app = app_with(140, 40, State::default());
    let _ = press(&mut app, KeyCode::Enter);
    let _ = arrive(
        &mut app,
        State {
            sources_form: Some(SourcesForm {
                sign_in: SignInState::SignedIn,
                lists: vec![ListChoice {
                    name: "Liked Songs".to_owned(),
                    id: sdl_core::LIKED_SONGS_ID.to_owned(),
                    count: 3,
                }]
                .into(),
                folders: Vec::new().into(),
            }),
            ..State::default()
        },
    );
    let said = footer(&mut app)?;
    assert!(said.contains("Space tick"), "{said}");
    // A song's detail in Review: the quick keys and `o`.
    let mut app = app_with(140, 40, State::default());
    let _ = press(&mut app, KeyCode::Char('r'));
    let _ = arrive(&mut app, review(&["Judy Is a Punk"]));
    let _ = press(&mut app, KeyCode::Enter);
    let said = footer(&mut app)?;
    for key in ["1-5 pick", "l later", "n never", "o open"] {
        assert!(said.contains(key), "{key}: {said}");
    }
    Ok(())
}

fn held(n: usize, title: &str) -> HeldSong {
    HeldSong {
        id: SongId(format!("s{n}")),
        song: song(title, "Artist"),
        sources: Vec::new(),
        candidates: vec![Candidate {
            video_id: format!("v{n}"),
            title: title.to_owned(),
            artists: vec!["Artist".to_owned()],
            album: None,
            duration: None,
        }],
        reason: "No match".to_owned(),
    }
}

fn review(titles: &[&str]) -> State {
    State {
        songs_open: Some(SongList::Review(
            titles
                .iter()
                .enumerate()
                .map(|(n, title)| held(n, title))
                .collect::<Vec<_>>()
                .into(),
        )),
        ..State::default()
    }
}

#[test]
fn enter_on_a_held_song_in_the_attention_list_opens_review_on_it() -> Test {
    let songs = vec![
        Attention {
            kind: AttentionKind::Failed,
            title: "Tadow".to_owned(),
            artist: String::new(),
            reason: "The download failed.".to_owned(),
        },
        Attention {
            kind: AttentionKind::Held,
            title: "Judy Is a Punk".to_owned(),
            artist: "Ramones".to_owned(),
            reason: "No match was close enough.".to_owned(),
        },
    ];
    let mut app = app_with(120, 40, State::default());
    let _ = press(&mut app, KeyCode::Char('a'));
    let _ = arrive(
        &mut app,
        State {
            songs_open: Some(SongList::Attention(songs.into())),
            ..State::default()
        },
    );
    let lines = draw(&mut app)?;
    // A failed song says what happens to it; the first song has the mark.
    assert!(shows(&lines, "tried again at the next sync"), "{lines:#?}");
    assert!(shows(&lines, "› ✗ Tadow"), "{lines:#?}");
    // Enter on a failed song does nothing; Down, then Enter on the held one opens Review.
    assert_eq!(press(&mut app, KeyCode::Enter), Vec::new());
    let _ = press(&mut app, KeyCode::Down);
    assert!(shows(&draw(&mut app)?, "› ⚑ Judy Is a Punk"));
    assert_eq!(
        press(&mut app, KeyCode::Enter),
        vec![
            Cmd::Send(Command::CloseAttention),
            Cmd::Send(Command::OpenReview(None)),
        ]
    );
    let _ = arrive(&mut app, review(&["Heart of Glass", "Judy Is a Punk"]));
    let lines = draw(&mut app)?;
    assert!(shows(&lines, "⌕ Judy Is a Punk"), "{lines:#?}");
    assert!(!shows(&lines, "Heart of Glass"), "{lines:#?}");
    Ok(())
}

#[test]
fn review_uses_the_room_a_tall_wide_terminal_has() -> Test {
    let titles: Vec<String> = (0..40).map(|n| format!("Song {n:02}")).collect();
    let titles: Vec<&str> = titles.iter().map(String::as_str).collect();
    let mut app = app_with(160, 45, State::default());
    let _ = press(&mut app, KeyCode::Char('r'));
    let _ = arrive(&mut app, review(&titles));
    let lines = draw(&mut app)?;
    let shown = titles.iter().filter(|title| shows(&lines, title)).count();
    assert!(shown > 20, "{shown}: {lines:#?}");
    // Paging moves by the rows shown.
    let _ = press(&mut app, KeyCode::PageDown);
    let lines = draw(&mut app)?;
    assert!(shows(&lines, &format!("› {}", titles[shown])), "{lines:#?}");
    Ok(())
}

fn snowsky() -> Device {
    Device {
        name: "SNOWSKY".to_owned(),
        mount_point: PathBuf::from("/Volumes/SNOWSKY"),
        volume_uuid: Some("U-1".to_owned()),
        free_bytes: 1,
        size_bytes: None,
        disk_image: false,
        not_mounted: None,
    }
}

#[test]
fn the_eject_question_warns_of_songs_an_import_from_that_player_has_not_brought_in() -> Test {
    let importing = State {
        eject: Some(snowsky()),
        sources: SourcesCard {
            lines: vec![SourceLine {
                id: SourceId(snowsky().id().to_owned()),
                kind: SourceKind::Player,
                name: "SNOWSKY".to_owned(),
                counts: SourceCounts {
                    downloaded: 5,
                    queued: 15,
                    ..SourceCounts::default()
                },
                last_sync: None,
                being_listed: false,
                listed: None,
            }]
            .into(),
            ..SourcesCard::default()
        },
        ..State::default()
    };
    let mut app = app_with(120, 30, importing);
    let lines = draw(&mut app)?;
    assert!(
        shows(&lines, "15 songs from SNOWSKY are not in yet"),
        "{lines:#?}"
    );
    // Nothing queued from it: no warning.
    let mut app = app_with(
        120,
        30,
        State {
            eject: Some(snowsky()),
            ..State::default()
        },
    );
    assert!(!shows(&draw(&mut app)?, "not in yet"));
    Ok(())
}

#[test]
fn u_syncs_the_ticked_sources_again_without_the_form_once_signed_in() -> Test {
    let line = |id: &str, kind| SourceLine {
        id: SourceId(id.to_owned()),
        kind,
        name: id.to_owned(),
        counts: SourceCounts::default(),
        last_sync: None,
        being_listed: false,
        listed: None,
    };
    let card = SourcesCard {
        lines: vec![
            line(sdl_core::LIKED_SONGS_ID, SourceKind::Liked),
            line("gym", SourceKind::SpotifyPlaylist),
            line("links", SourceKind::SingleLinks),
        ]
        .into(),
        ..SourcesCard::default()
    };
    let mut app = app_with(
        140,
        40,
        State {
            sources: card.clone(),
            ..State::default()
        },
    );
    assert!(footer(&mut app)?.contains("u sync again"));
    // `u` asks for the sign-in as the form would; while it is checked the form shows.
    assert_eq!(
        press(&mut app, KeyCode::Char('u')),
        vec![Cmd::Send(Command::OpenSources)]
    );
    let checking = State {
        sources: card.clone(),
        sources_form: Some(SourcesForm {
            sign_in: SignInState::Checking,
            lists: Vec::new().into(),
            folders: Vec::new().into(),
        }),
        ..State::default()
    };
    assert_eq!(arrive(&mut app, checking), Vec::new());
    assert!(shows(&draw(&mut app)?, "Checking your sign-in"));
    // Signed in with the lists: the listed sources ticked before are synced, and the form
    // closes.
    let signed = State {
        sources: card,
        sources_form: Some(SourcesForm {
            sign_in: SignInState::SignedIn,
            lists: vec![ListChoice {
                name: "Liked Songs".to_owned(),
                id: sdl_core::LIKED_SONGS_ID.to_owned(),
                count: 3,
            }]
            .into(),
            folders: Vec::new().into(),
        }),
        ..State::default()
    };
    assert_eq!(
        arrive(&mut app, signed),
        vec![Cmd::Send(Command::StartSourcesSync {
            ticked: vec![
                SourceId(sdl_core::LIKED_SONGS_ID.to_owned()),
                SourceId("gym".to_owned()),
                SourceId("links".to_owned()),
            ],
            import: None,
        })]
    );
    assert!(!shows(&draw(&mut app)?, "Sync"));
    Ok(())
}
