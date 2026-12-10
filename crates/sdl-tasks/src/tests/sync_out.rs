//! A sync out run through the stage loop, to a folder and to a player (F10, F11).

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::sync_out::{SyncOutArgs, run_sync};
use sdl_core::{
    Destination, DestinationChoice, Device, DownloadOutcome, Entry, Format, Library, LibraryId,
    Page, Place, Route, SongSource, Source, SourceId, SourceKind, Stage, WantedSong,
};
use sdl_devices::{SendSong, Target, plan};
use sdl_store::{DiskSpace, Holds, Session, SongSelection, Store};
use tokio::sync::{Notify, watch};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn song(id: &str, title: &str) -> WantedSong {
    WantedSong {
        source: SongSource::Spotify {
            track_id: id.to_owned(),
        },
        title: title.to_owned(),
        artists: vec!["Band".to_owned()],
        album: Some("Record".to_owned()),
        album_artist: None,
        track_number: None,
        disc_number: None,
        date: None,
        isrc: None,
        duration: Some(Duration::from_secs(200)),
        cover_url: None,
    }
}

/// A library of two downloaded songs, with their files, in a store in memory.
fn library_with_two_songs(root: &Path) -> Result<(Store, Library), Box<dyn std::error::Error>> {
    library_with(root, &[("s1", "A"), ("s2", "B")])
}

/// A library of downloaded songs (ID and title), with their files, in a store in memory.
fn library_with(
    root: &Path,
    songs: &[(&str, &str)],
) -> Result<(Store, Library), Box<dyn std::error::Error>> {
    let store = Store::open_in_memory()?;
    store.save_library(&LibraryId::Own, "Me")?;
    store.set_session(Session::LibrariesFound(vec![LibraryId::Own]))?;
    let library = Library::at("Me", &root.join("Me"), true);
    let liked = Source {
        id: SourceId("liked-songs".to_owned()),
        kind: SourceKind::Liked,
        name: "Liked Songs".to_owned(),
        address: None,
    };
    let mut listing = store.begin_listing(&LibraryId::Own, &liked)?;
    listing.add_page(&Page {
        entries: songs
            .iter()
            .map(|(id, title)| Entry::Wanted {
                song: Box::new(song(id, title)),
                route: Route::Search,
            })
            .collect(),
        unreadable: 0,
    })?;
    listing.finish(1)?;
    for claimed in store.claim(Stage::Download, songs.len())? {
        let path = Place::of(&library, &claimed.song).path(Format::Opus);
        std::fs::create_dir_all(path.parent().ok_or("no folder")?)?;
        std::fs::write(&path, b"audio")?;
        store.settle_download(
            &claimed.id,
            &DownloadOutcome::Landed {
                path,
                format: Format::Opus,
                has_cover: false,
            },
            2,
        )?;
    }
    Ok((store, library))
}

fn args(
    store: &Store,
    library: &Library,
    music_root: &Path,
    target: Target,
    destination: Destination,
    player: Option<Device>,
) -> Result<SyncOutArgs, Box<dyn std::error::Error>> {
    let songs: Vec<SendSong> = store
        .select(&LibraryId::Own, &SongSelection::Whole)?
        .into_iter()
        .map(|selected| SendSong {
            relative: Place::at(library, &selected.place).relative(selected.format),
            id: selected.id,
            file: selected.file,
        })
        .collect();
    let choice = DestinationChoice::default();
    let sync = plan(target, songs, Vec::new(), music_root, &choice)?;
    Ok(SyncOutArgs {
        store: store.clone(),
        changed: Arc::new(Notify::new()),
        sync,
        destination,
        library: LibraryId::Own,
        choice,
        space: None,
        player,
        parallelism: 2,
    })
}

fn now() -> Result<u64, Box<dyn std::error::Error>> {
    Ok(SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs())
}

/// Lets the copy held by the pipe at `pipe` end, from a thread nothing joins: opening a pipe to
/// write waits for its reader. It opens and closes more than once because a reader whose open
/// returns after the writer has closed waits for another writer before it sees the end.
fn let_go(pipe: std::path::PathBuf) {
    std::thread::spawn(move || {
        for _ in 0..200 {
            drop(std::fs::OpenOptions::new().write(true).open(&pipe));
            std::thread::sleep(Duration::from_millis(5));
        }
    });
}

/// Runs a test whose sync is held at a pipe that nothing ever writes to. The thread reading the
/// pipe never ends, so the runtime is dropped without waiting for it.
fn with_a_held_sync(test: impl Future<Output = TestResult>) -> TestResult {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let result = runtime.block_on(test);
    runtime.shutdown_background();
    result
}

#[tokio::test]
async fn each_file_written_is_noted_and_recorded_at_the_destination_and_a_folder_gets_no_eject_offer()
-> TestResult {
    let root = tempfile::tempdir()?;
    let out = tempfile::tempdir()?;
    let (store, library) = library_with_two_songs(root.path())?;
    let destination = Destination::folder(out.path());
    let args = args(
        &store,
        &library,
        root.path(),
        Target::Folder(out.path().to_path_buf()),
        destination,
        None,
    )?;
    let (_stop, stopped) = watch::channel(false);
    let end = run_sync(args, stopped).await;
    assert!(end.completed);
    assert!(out.path().join("Band/Record/A.opus").is_file());
    assert!(out.path().join("Band/Record/B.opus").is_file());
    let state = store.state(&LibraryId::Own, now()?)?;
    let line = state
        .destinations
        .lines
        .first()
        .ok_or("the destination has no line")?;
    assert_eq!((line.songs_there, line.last_sync.is_some()), (2, true));
    assert_eq!(state.destinations.finished.in_last_five_minutes(), 2);
    assert_eq!(state.eject, None);
    assert!(state.notices.is_empty(), "{:?}", state.notices);
    Ok(())
}

fn player(mount: &Path) -> Device {
    Device {
        name: "SNOWSKY".to_owned(),
        mount_point: mount.to_path_buf(),
        volume_uuid: Some("U-1".to_owned()),
        free_bytes: 1_000_000,
        size_bytes: Some(2_000_000),
        disk_image: false,
        not_mounted: None,
    }
}

#[tokio::test]
async fn a_completed_sync_to_a_player_offers_it_for_eject_and_a_stopped_one_does_not() -> TestResult
{
    let root = tempfile::tempdir()?;
    let (store, library) = library_with_two_songs(root.path())?;
    let card = tempfile::tempdir()?;
    let device = player(card.path());
    let ran = args(
        &store,
        &library,
        root.path(),
        Target::Player(device.clone()),
        Destination::player(&device),
        Some(device.clone()),
    )?;
    let (_stop, stopped) = watch::channel(false);
    let end = run_sync(ran, stopped).await;
    assert!(end.completed);
    assert!(card.path().join("Music/Band/Record/A.opus").is_file());
    assert_eq!(
        store.state(&LibraryId::Own, now()?)?.eject,
        Some(device.clone())
    );

    // A second player, stopped before its first file: the file in hand is finished, no more, and
    // nothing is offered.
    let (store, library) = library_with_two_songs(root.path())?;
    let other = tempfile::tempdir()?;
    let device = player(other.path());
    let mut stopping = args(
        &store,
        &library,
        root.path(),
        Target::Player(device.clone()),
        Destination::player(&device),
        Some(device.clone()),
    )?;
    stopping.parallelism = 1;
    let (_stop, stopped) = watch::channel(true);
    let end = run_sync(stopping, stopped).await;
    assert!(!end.completed);
    assert_eq!(store.state(&LibraryId::Own, now()?)?.eject, None);
    let written = ["A", "B"]
        .iter()
        .filter(|title| {
            other
                .path()
                .join(format!("Music/Band/Record/{title}.opus"))
                .is_file()
        })
        .count();
    assert_eq!(written, 1);
    Ok(())
}

#[test]
fn start_remembers_the_destination_with_its_choices_and_space_before_the_sync_ends() -> TestResult {
    with_a_held_sync(async {
        let root = tempfile::tempdir()?;
        let out = tempfile::tempdir()?;
        let (store, library) = library_with_two_songs(root.path())?;
        let mut args = args(
            &store,
            &library,
            root.path(),
            Target::Folder(out.path().to_path_buf()),
            Destination::folder(out.path()),
            None,
        )?;
        // Once planned, each song's file becomes a pipe that holds the copy until something is
        // written to it, so the sync cannot reach its end while the test looks.
        let pipes: Vec<_> = store
            .select(&LibraryId::Own, &SongSelection::Whole)?
            .into_iter()
            .map(|selected| selected.file)
            .collect();
        for pipe in &pipes {
            std::fs::remove_file(pipe)?;
            assert!(
                std::process::Command::new("mkfifo")
                    .arg(pipe)
                    .status()?
                    .success()
            );
        }
        args.choice = DestinationChoice {
            keep_cover: false,
            ..DestinationChoice::default()
        };
        args.space = Some(DiskSpace {
            free_bytes: Some(777),
            size_bytes: Some(999),
        });
        let (_stop, stopped) = watch::channel(false);
        let running = tokio::spawn(run_sync(args, stopped));
        let seen = async {
            loop {
                let state = store.state(&LibraryId::Own, now()?)?;
                if let Some(line) = state.destinations.lines.first() {
                    return Ok::<_, Box<dyn std::error::Error>>((
                        line.choice.keep_cover,
                        line.free_bytes,
                        line.size_bytes,
                    ));
                }
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        };
        let remembered = tokio::time::timeout(Duration::from_secs(3), seen).await;
        // The sync is cut off here: nothing after Start's own saving may be needed.
        running.abort();
        let remembered = remembered.map_err(|_| "the destination was never remembered")??;
        assert_eq!(remembered, (false, Some(777), Some(999)));
        Ok(())
    })
}

#[tokio::test]
async fn a_later_sync_of_one_playlist_leaves_the_record_of_the_songs_it_did_not_look_for()
-> TestResult {
    let root = tempfile::tempdir()?;
    let out = tempfile::tempdir()?;
    let (store, library) = library_with(root.path(), &[("s1", "A"), ("s2", "B"), ("s3", "C")])?;
    let destination = Destination::folder(out.path());
    let whole = args(
        &store,
        &library,
        root.path(),
        Target::Folder(out.path().to_path_buf()),
        destination.clone(),
        None,
    )?;
    let (_stop, stopped) = watch::channel(false);
    assert!(run_sync(whole, stopped).await.completed);

    let mix = Source {
        id: SourceId("mix".to_owned()),
        kind: SourceKind::SpotifyPlaylist,
        name: "Mix".to_owned(),
        address: None,
    };
    let mut listing = store.begin_listing(&LibraryId::Own, &mix)?;
    listing.add_page(&Page {
        entries: vec![Entry::Wanted {
            song: Box::new(song("s1", "A")),
            route: Route::Search,
        }],
        unreadable: 0,
    })?;
    listing.finish(1)?;
    let songs: Vec<SendSong> = store
        .select(
            &LibraryId::Own,
            &SongSelection::Sources(vec![mix.id.clone()]),
        )?
        .into_iter()
        .map(|selected| SendSong {
            relative: Place::at(&library, &selected.place).relative(selected.format),
            id: selected.id,
            file: selected.file,
        })
        .collect();
    assert_eq!(songs.len(), 1);
    let choice = DestinationChoice::default();
    let sync = plan(
        Target::Folder(out.path().to_path_buf()),
        songs,
        Vec::new(),
        root.path(),
        &choice,
    )?;
    let second = SyncOutArgs {
        store: store.clone(),
        changed: Arc::new(Notify::new()),
        sync,
        destination,
        library: LibraryId::Own,
        choice,
        space: None,
        player: None,
        parallelism: 2,
    };
    let (_stop, stopped) = watch::channel(false);
    tokio::time::timeout(Duration::from_secs(3), run_sync(second, stopped))
        .await
        .map_err(|_| "the sync of songs that are all there never ended")?;
    let state = store.state(&LibraryId::Own, now()?)?;
    let line = state
        .destinations
        .lines
        .first()
        .ok_or("the destination has no line")?;
    assert_eq!(line.songs_there, 3);
    Ok(())
}

#[tokio::test]
async fn a_planned_song_that_was_not_written_is_recorded_as_not_there() -> TestResult {
    let root = tempfile::tempdir()?;
    let out = tempfile::tempdir()?;
    let (store, library) = library_with_two_songs(root.path())?;
    let destination = Destination::folder(out.path());
    let ran = args(
        &store,
        &library,
        root.path(),
        Target::Folder(out.path().to_path_buf()),
        destination.clone(),
        None,
    )?;
    // B was recorded there once; its library file is gone by the time it is copied.
    let selected = store.select(&LibraryId::Own, &SongSelection::Whole)?;
    let b = selected
        .iter()
        .find(|selected| selected.file.ends_with("B.opus"))
        .ok_or("no B")?;
    store.remember_destination(&destination, &DestinationChoice::default(), None, None)?;
    store.record_holds(
        &destination.id,
        &LibraryId::Own,
        std::slice::from_ref(&b.id),
        &[],
        now()?,
        Holds::Scanned,
    )?;
    std::fs::remove_file(&b.file)?;
    let (_stop, stopped) = watch::channel(false);
    assert!(!run_sync(ran, stopped).await.completed);
    let state = store.state(&LibraryId::Own, now()?)?;
    let line = state
        .destinations
        .lines
        .first()
        .ok_or("the destination has no line")?;
    assert_eq!(line.songs_there, 1);
    Ok(())
}

#[tokio::test]
async fn a_stopped_sync_leaves_the_record_of_the_songs_it_never_tried() -> TestResult {
    let root = tempfile::tempdir()?;
    let out = tempfile::tempdir()?;
    let (store, library) = library_with_two_songs(root.path())?;
    let destination = Destination::folder(out.path());
    let mut ran = args(
        &store,
        &library,
        root.path(),
        Target::Folder(out.path().to_path_buf()),
        destination.clone(),
        None,
    )?;
    // Both songs were recorded there by an earlier sync; this plan is older than that record.
    let ids: Vec<_> = store
        .select(&LibraryId::Own, &SongSelection::Whole)?
        .into_iter()
        .map(|selected| selected.id)
        .collect();
    store.remember_destination(&destination, &DestinationChoice::default(), None, None)?;
    store.record_holds(
        &destination.id,
        &LibraryId::Own,
        &ids,
        &[],
        now()?,
        Holds::Synced,
    )?;
    // Stopped at once with one file at a time: one is written, the other is never tried.
    ran.parallelism = 1;
    let (_stop, stopped) = watch::channel(true);
    assert!(!run_sync(ran, stopped).await.completed);
    let state = store.state(&LibraryId::Own, now()?)?;
    let line = state
        .destinations
        .lines
        .first()
        .ok_or("the destination has no line")?;
    assert_eq!(line.songs_there, 2);
    Ok(())
}

#[test]
fn each_file_is_recorded_as_there_when_it_is_written_not_at_the_syncs_end() -> TestResult {
    with_a_held_sync(async {
        let root = tempfile::tempdir()?;
        let out = tempfile::tempdir()?;
        let (store, library) = library_with_two_songs(root.path())?;
        let mut args = args(
            &store,
            &library,
            root.path(),
            Target::Folder(out.path().to_path_buf()),
            Destination::folder(out.path()),
            None,
        )?;
        args.parallelism = 1;
        // Once planned, B's file becomes a pipe that holds its copy, so the sync cannot end.
        let pipe = store
            .select(&LibraryId::Own, &SongSelection::Whole)?
            .into_iter()
            .map(|selected| selected.file)
            .find(|file| file.ends_with("B.opus"))
            .ok_or("no B")?;
        std::fs::remove_file(&pipe)?;
        assert!(
            std::process::Command::new("mkfifo")
                .arg(&pipe)
                .status()?
                .success()
        );
        let (_stop, stopped) = watch::channel(false);
        let running = tokio::spawn(run_sync(args, stopped));
        let seen = async {
            loop {
                let state = store.state(&LibraryId::Own, now()?)?;
                if let Some(line) = state.destinations.lines.first()
                    && line.songs_there == 1
                {
                    return Ok::<_, Box<dyn std::error::Error>>(line.to_copy());
                }
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        };
        let during = tokio::time::timeout(Duration::from_secs(3), seen).await;
        running.abort();
        assert_eq!(
            during.map_err(|_| "A was never recorded while the sync ran")??,
            1
        );
        Ok(())
    })
}

#[test]
fn a_sync_out_says_where_it_goes_how_far_it_has_got_and_the_songs_in_hand() -> TestResult {
    with_a_held_sync(async {
        let root = tempfile::tempdir()?;
        let out = tempfile::tempdir()?;
        let (store, library) = library_with_two_songs(root.path())?;
        let destination = Destination::folder(out.path());
        let args = args(
            &store,
            &library,
            root.path(),
            Target::Folder(out.path().to_path_buf()),
            destination.clone(),
            None,
        )?;
        // Each song's file is a pipe that holds its copy until something is written to it.
        let pipes: Vec<_> = store
            .select(&LibraryId::Own, &SongSelection::Whole)?
            .into_iter()
            .map(|selected| selected.file)
            .collect();
        for pipe in &pipes {
            std::fs::remove_file(pipe)?;
            assert!(
                std::process::Command::new("mkfifo")
                    .arg(pipe)
                    .status()?
                    .success()
            );
        }
        let (_stop, stopped) = watch::channel(false);
        let running = tokio::spawn(run_sync(args, stopped));
        let seen = async {
            loop {
                let progress = store.state(&LibraryId::Own, now()?)?.destinations.sync_out;
                if let Some(progress) = progress.filter(|progress| progress.in_hand.len() == 2) {
                    return Ok::<_, Box<dyn std::error::Error>>(progress);
                }
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        };
        let progress = tokio::time::timeout(Duration::from_secs(3), seen).await;
        let progress = progress.map_err(|_| "the progress never showed both songs in hand")??;
        assert_eq!(
            (progress.destination, progress.done, progress.total),
            (destination.id, 0, 2)
        );
        let mut titles: Vec<String> = progress
            .in_hand
            .into_iter()
            .map(|song| song.title)
            .collect();
        titles.sort();
        assert_eq!(titles, vec!["A".to_owned(), "B".to_owned()]);
        for pipe in pipes {
            let_go(pipe);
        }
        // Ended: no progress is left.
        let end = tokio::time::timeout(Duration::from_secs(3), running).await??;
        assert!(end.completed);
        assert_eq!(
            store.state(&LibraryId::Own, now()?)?.destinations.sync_out,
            None
        );
        Ok(())
    })
}
