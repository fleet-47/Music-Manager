use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crossterm::event::KeyCode;
use sdl::app::{App, Msg};
use sdl::wake::next_wake;
use sdl_core::{
    Destination, DestinationLine, DestinationsCard, DestinationsForm, Device, LibraryCard,
    PlanStatus, SongSource, SourceCounts, SourceId, SourceKind, SourceLine, SourcesCard, State,
    WantedSong,
};

use crate::Test;
use crate::support::{app_with, press};

fn song() -> WantedSong {
    WantedSong {
        source: SongSource::Spotify {
            track_id: "t".to_owned(),
        },
        title: "T".to_owned(),
        artists: Vec::new(),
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

fn player() -> Device {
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

/// A state with a folder destination, a player and the Destinations form open on `plan`.
fn planning(plan: Option<PlanStatus>) -> State {
    State {
        players: vec![player()].into(),
        destinations: DestinationsCard {
            lines: vec![DestinationLine {
                destination: Destination::folder(Path::new("/x/Out")),
                plugged_in: false,
                choice: sdl_core::DestinationChoice::default(),
                other_library: None,
                songs_in_selection: 0,
                songs_there: 0,
                free_bytes: None,
                size_bytes: None,
                last_sync: None,
                last_scan: None,
            }]
            .into(),
            ..DestinationsCard::default()
        },
        destinations_form: Some(DestinationsForm {
            playlists: Vec::new().into(),
            folders: Vec::new().into(),
            plan,
        }),
        ..State::default()
    }
}

fn hundredth(app: &App) -> Option<Duration> {
    next_wake(app)
}

const TENTH: Option<Duration> = Some(Duration::from_millis(100));

#[test]
fn the_loop_wakes_only_while_something_changes_on_its_own() -> Test {
    // Idle: no timer at all.
    assert_eq!(hundredth(&app_with(120, 30, State::default())), None);
    // An effect playing: about 30 frames a second.
    let mut app = app_with(120, 30, State::default());
    app.animating = true;
    assert_eq!(next_wake(&app), Some(Duration::from_millis(33)));
    // Downloads in hand.
    let downloading = State {
        sources: SourcesCard {
            in_hand: vec![song()],
            ..SourcesCard::default()
        },
        ..State::default()
    };
    assert_eq!(hundredth(&app_with(120, 30, downloading)), TENTH);
    // A listing.
    let listing = State {
        sources: SourcesCard {
            lines: vec![SourceLine {
                id: SourceId("gym".to_owned()),
                kind: SourceKind::SpotifyPlaylist,
                name: "Gym".to_owned(),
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
    assert_eq!(hundredth(&app_with(120, 30, listing)), TENTH);
    // A sync out.
    let syncing = State {
        destinations: DestinationsCard {
            sync_out_running: true,
            ..DestinationsCard::default()
        },
        ..State::default()
    };
    assert_eq!(hundredth(&app_with(120, 30, syncing)), TENTH);
    // The genre stage alone: nothing, its mark changes once per song.
    let genres = State {
        library: LibraryCard {
            in_hand: Some(song()),
            ..LibraryCard::default()
        },
        ..State::default()
    };
    assert_eq!(hundredth(&app_with(120, 30, genres)), None);
    // A form that is busy: the Destinations form while its plan is worked out.
    let mut app = app_with(
        120,
        30,
        State {
            destinations_form: None,
            ..planning(None)
        },
    );
    let _ = press(&mut app, KeyCode::Right);
    let _ = press(&mut app, KeyCode::Right);
    let _ = press(&mut app, KeyCode::Enter);
    let _ = app.update(
        Msg::State(Box::new(planning(Some(PlanStatus::Working)))),
        Instant::now(),
    );
    assert_eq!(next_wake(&app), TENTH);

    // The eject question on top: when its number next changes.
    let start = Instant::now();
    let mut app = app_with(120, 30, State::default());
    let offer = State {
        eject: Some(player()),
        ..State::default()
    };
    let _ = app.update(Msg::State(Box::new(offer)), start);
    assert_eq!(next_wake(&app), Some(Duration::from_secs(1)));
    let later = start
        .checked_add(Duration::from_millis(500))
        .ok_or("instant")?;
    let _ = app.update(Msg::Wake, later);
    assert_eq!(next_wake(&app), Some(Duration::from_millis(500)));
    // The shortest wins.
    app.animating = true;
    assert_eq!(next_wake(&app), Some(Duration::from_millis(33)));
    Ok(())
}
