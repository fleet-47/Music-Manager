use std::path::{Path, PathBuf};
use std::time::Instant;

use crossterm::event::KeyCode;
use sdl::app::{App, Cmd, Msg};
use sdl_core::{
    Attention, AttentionKind, Command, Destination, DestinationLine, DestinationsCard, Device,
    SongList, SourcesCard, State,
};

use crate::Test;
use crate::support::{app_with, draw, press, shows};

fn send(command: Command) -> Vec<Cmd> {
    vec![Cmd::Send(command)]
}

fn with_player(paused: bool) -> State {
    let player = Device {
        name: "SNOWSKY".to_owned(),
        mount_point: PathBuf::from("/Volumes/SNOWSKY"),
        volume_uuid: Some("U-1".to_owned()),
        free_bytes: 1,
        size_bytes: None,
        disk_image: false,
        not_mounted: None,
    };
    State {
        players: vec![player.clone()].into(),
        sources: SourcesCard {
            downloads_paused: paused,
            ..SourcesCard::default()
        },
        destinations: DestinationsCard {
            lines: vec![
                DestinationLine {
                    destination: Destination::player(&player),
                    plugged_in: true,
                    choice: sdl_core::DestinationChoice::default(),
                    other_library: None,
                    songs_in_selection: 0,
                    songs_there: 0,
                    free_bytes: None,
                    size_bytes: None,
                    last_sync: None,
                    last_scan: None,
                },
                DestinationLine {
                    destination: Destination::folder(Path::new("/Users/x/Out")),
                    plugged_in: false,
                    choice: sdl_core::DestinationChoice::default(),
                    other_library: None,
                    songs_in_selection: 0,
                    songs_there: 0,
                    free_bytes: None,
                    size_bytes: None,
                    last_sync: None,
                    last_scan: None,
                },
            ]
            .into(),
            ..DestinationsCard::default()
        },
        ..State::default()
    }
}

fn arrive(app: &mut App, state: State) {
    let _ = app.update(Msg::State(Box::new(state)), Instant::now());
}

#[test]
fn the_stage_keys_pause_stop_ask_for_genres_open_the_attention_list_and_ask_to_eject() -> Test {
    // `s` on Sources pauses downloads, or resumes them when they are paused.
    let mut app = app_with(120, 40, with_player(false));
    assert_eq!(
        press(&mut app, KeyCode::Char('s')),
        send(Command::PauseDownloads)
    );
    arrive(&mut app, with_player(true));
    assert_eq!(
        press(&mut app, KeyCode::Char('s')),
        send(Command::ResumeDownloads)
    );
    // `g` asks for genres again, from any card.
    assert_eq!(
        press(&mut app, KeyCode::Char('g')),
        send(Command::AskGenresAgain)
    );
    // `s` on Destinations stops the sync out.
    let _ = press(&mut app, KeyCode::Left);
    assert_eq!(
        press(&mut app, KeyCode::Char('s')),
        send(Command::StopSyncOut)
    );

    // `a` asks for the attention list and lists the songs the state then holds.
    assert_eq!(
        press(&mut app, KeyCode::Char('a')),
        send(Command::OpenAttention)
    );
    let songs = vec![
        Attention {
            kind: AttentionKind::Held,
            title: "Judy Is a Punk".to_owned(),
            artist: "Ramones".to_owned(),
            reason: "No YouTube Music match was close enough.".to_owned(),
        },
        Attention {
            kind: AttentionKind::Failed,
            title: "Tadow".to_owned(),
            artist: String::new(),
            reason: "The download failed.".to_owned(),
        },
    ];
    arrive(
        &mut app,
        State {
            songs_open: Some(SongList::Attention(songs.into())),
            ..with_player(true)
        },
    );
    let lines = draw(&mut app)?;
    for text in [
        "Judy Is a Punk · Ramones",
        "No YouTube Music match was close enough.",
        "Tadow",
        "The download failed.",
    ] {
        assert!(shows(&lines, text), "{text}: {lines:#?}");
    }
    // A long list scrolls, and never past its last line.
    let many: Vec<Attention> = (0..30)
        .map(|n| Attention {
            kind: AttentionKind::Held,
            title: format!("Song {n}"),
            artist: "Artist".to_owned(),
            reason: "No match.".to_owned(),
        })
        .collect();
    arrive(
        &mut app,
        State {
            songs_open: Some(SongList::Attention(many.into())),
            ..with_player(true)
        },
    );
    assert!(!shows(&draw(&mut app)?, "Song 29"));
    let _ = press(&mut app, KeyCode::End);
    let _ = press(&mut app, KeyCode::Down);
    let lines = draw(&mut app)?;
    assert!(
        shows(&lines, "Song 29") && !shows(&lines, "Song 0 "),
        "{lines:#?}"
    );
    assert_eq!(press(&mut app, KeyCode::Esc), send(Command::CloseAttention));

    // `e` asks to eject the chosen plugged-in player.
    arrive(&mut app, with_player(true));
    assert_eq!(press(&mut app, KeyCode::Char('e')), Vec::new());
    let lines = draw(&mut app)?;
    assert!(shows(&lines, "Eject SNOWSKY?"), "{lines:#?}");
    Ok(())
}
