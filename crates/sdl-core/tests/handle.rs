//! The handle between the screen and the pipeline (F11), checked through sdl-core's public types.

use std::path::Path;

use sdl_core::{
    Command, Destination, DestinationAnswer, DestinationChoice, Device, Event, EventKind, Offer,
    Snapshot, connect,
};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn player() -> Device {
    Device {
        name: "SNOWSKY".into(),
        mount_point: "/Volumes/SNOWSKY".into(),
        volume_uuid: Some("U-1".into()),
        free_bytes: 1,
        disk_image: false,
        not_mounted: None,
    }
}

#[tokio::test]
async fn a_command_sent_by_the_screen_arrives_at_the_pipeline_and_nowhere_else() -> TestResult {
    let (mut screen, mut pipeline) = connect();
    screen.commands.send(Command::AskGenresAgain)?;
    assert_eq!(
        pipeline.commands.recv().await,
        Some(Command::AskGenresAgain)
    );
    assert!(
        screen.events.try_recv().is_err(),
        "a command is not an event"
    );
    Ok(())
}

#[tokio::test]
async fn an_event_sent_by_the_pipeline_arrives_at_the_screen() -> TestResult {
    let (mut screen, mut pipeline) = connect();
    let eject = EventKind::SyncCompleted { player: player() };
    pipeline.events.send(Event {
        kind: eject.clone(),
    })?;
    assert_eq!(screen.events.recv().await, Some(Event { kind: eject }));
    assert!(
        pipeline.commands.try_recv().is_err(),
        "an event is not a command"
    );
    Ok(())
}

#[tokio::test]
async fn a_published_snapshot_is_what_the_screen_then_holds() -> TestResult {
    let (mut screen, pipeline) = connect();
    assert_eq!(*screen.snapshot.borrow(), Snapshot::default());
    let published = Snapshot {
        downloads_paused: true,
        ..Snapshot::default()
    };
    pipeline.snapshot.send(published.clone())?;
    screen.snapshot.changed().await?;
    assert_eq!(*screen.snapshot.borrow_and_update(), published);
    Ok(())
}

#[tokio::test]
async fn every_command_of_the_pipeline_can_be_sent() -> TestResult {
    let (screen, mut pipeline) = connect();
    let folder = Destination::folder(Path::new("/Users/me/Music-converted"));
    let commands = vec![
        Command::OpenSources,
        Command::StartSourcesSync {
            ticked: Vec::new(),
            import: None,
        },
        Command::AddLinks(vec!["https://music.youtube.com/watch?v=x".into()]),
        Command::ApplyReview(Vec::new()),
        Command::PauseDownloads,
        Command::ResumeDownloads,
        Command::AskGenresAgain,
        Command::ChooseLibrary(sdl_core::LibraryId::Own),
        Command::MakeLibrary("Sam".into()),
        Command::Offer(Offer::Devices),
        Command::Offer(Offer::Playlists),
        Command::Offer(Offer::Folders(player())),
        Command::Answer(DestinationAnswer {
            destination: folder,
            choice: DestinationChoice::default(),
        }),
        Command::Go,
        Command::Cancel,
        Command::StopSyncOut,
        Command::Eject(player()),
        Command::InstallTools,
        Command::Quit,
    ];
    for command in &commands {
        screen.commands.send(command.clone())?;
    }
    for expected in commands {
        assert_eq!(pipeline.commands.recv().await, Some(expected));
    }
    Ok(())
}

/// Names each event of F11's list with no wildcard arm, so an event the spec does not list (a
/// run-reporting one the snapshot carries) makes this fail to compile.
fn is_listed_in_f11(kind: &EventKind) -> bool {
    match kind {
        EventKind::SignIn(_)
        | EventKind::Lists(_)
        | EventKind::RateLimited { .. }
        | EventKind::Devices(_)
        | EventKind::Playlists(_)
        | EventKind::Folders(_)
        | EventKind::Plan(_)
        | EventKind::SyncCompleted { .. }
        | EventKind::Error(_)
        | EventKind::Problem(_) => true,
    }
}

#[test]
fn the_event_enum_holds_only_the_events_f11_lists() {
    assert!(is_listed_in_f11(&EventKind::Folders(Vec::new())));
}
