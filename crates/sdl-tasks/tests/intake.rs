//! Intake's outcome for one claimed song (F3), with a stand-in for what comes from `YouTube`.

use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use futures::future::BoxFuture;
use sdl_core::{
    Candidate, Claimed, Config, DownloadOutcome, Format, Library, LibraryId, MatchOutcome, Place,
    Route, ScratchFolder, SongId, SongSource, WantedSong,
};
use sdl_tasks::intake::{Fetching, Got, Intake};
use sdl_youtube::{Audio, YoutubeError};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn config(root: &Path) -> Config {
    Config {
        client_id: "id".to_owned(),
        music_root: root.to_path_buf(),
        my_library: "Me".to_owned(),
        download_jobs: NonZeroUsize::MIN,
        animations: true,
    }
}

fn song() -> WantedSong {
    WantedSong {
        source: SongSource::Spotify {
            track_id: "s1".to_owned(),
        },
        title: "Title".to_owned(),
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

fn claimed(route: Route) -> Claimed {
    Claimed {
        id: SongId("id-1".to_owned()),
        library: LibraryId::Own,
        song: song(),
        route,
    }
}

/// A stand-in for `YouTube` that counts what is asked of it and answers with an error.
#[derive(Default)]
struct Asked {
    calls: AtomicUsize,
}

impl Fetching for Asked {
    fn find<'a>(&'a self, _song: &'a WantedSong) -> BoxFuture<'a, MatchOutcome> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Box::pin(async { MatchOutcome::Failed("not asked for".to_owned()) })
    }

    fn fetch<'a>(
        &'a self,
        _url: &'a str,
        _audio: Audio,
        _music_root: &'a Path,
    ) -> BoxFuture<'a, Result<Got, YoutubeError>> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Box::pin(async { Err(YoutubeError::YtDlp("not asked for".to_owned())) })
    }
}

#[tokio::test]
async fn a_file_already_at_the_songs_place_is_the_answer_without_searching_or_fetching()
-> TestResult {
    let root = tempfile::tempdir()?;
    let cfg = config(root.path());
    let library = Library::mine(&cfg);
    let there = Place::of(&library, &song()).path(Format::Mp3);
    std::fs::create_dir_all(there.parent().map_or(PathBuf::new(), Path::to_path_buf))?;
    std::fs::write(&there, b"audio")?;
    let asked = Arc::new(Asked::default());
    let intake = Intake::new(cfg, Arc::clone(&asked) as Arc<dyn Fetching>);
    let outcome = intake
        .take(&claimed(Route::Search))
        .await
        .map_err(|info| info.message)?;
    assert_eq!(
        outcome,
        DownloadOutcome::Landed {
            path: there,
            format: Format::Mp3,
            has_cover: false,
        }
    );
    assert_eq!(asked.calls.load(Ordering::SeqCst), 0);
    Ok(())
}

#[tokio::test]
async fn a_song_another_library_has_at_the_same_place_is_copied_and_landed() -> TestResult {
    let root = tempfile::tempdir()?;
    let cfg = config(root.path());
    let others = Library::at("Sam", &root.path().join("Sam"), false);
    let theirs = Place::of(&others, &song()).path(Format::M4a);
    std::fs::create_dir_all(theirs.parent().map_or(PathBuf::new(), Path::to_path_buf))?;
    std::fs::write(&theirs, b"their audio")?;
    let asked = Arc::new(Asked::default());
    let intake = Intake::new(cfg.clone(), Arc::clone(&asked) as Arc<dyn Fetching>);
    let outcome = intake
        .take(&claimed(Route::Search))
        .await
        .map_err(|info| info.message)?;
    let mine = Place::of(&Library::mine(&cfg), &song()).path(Format::M4a);
    assert_eq!(
        outcome,
        DownloadOutcome::Landed {
            path: mine.clone(),
            format: Format::M4a,
            has_cover: false,
        }
    );
    assert_eq!(std::fs::read(&mine)?, b"their audio");
    assert_eq!(std::fs::read(&theirs)?, b"their audio");
    assert_eq!(asked.calls.load(Ordering::SeqCst), 0);
    Ok(())
}

/// One second of real Opus audio, made with `ffmpeg`.
fn make_opus(path: &Path) -> TestResult {
    let made = std::process::Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=1",
        ])
        .args(["-c:a", "libopus", "-y"])
        .arg(path)
        .status()?;
    assert!(made.success(), "ffmpeg could not make {}", path.display());
    Ok(())
}

/// A stand-in for `YouTube` with an answer to the search; a fetch makes a real Opus file in a
/// scratch folder and notes the address and kind of audio asked for.
struct Scripted {
    found: MatchOutcome,
    fetched: Mutex<Vec<(String, Audio)>>,
    searched: AtomicUsize,
}

impl Scripted {
    fn new(found: MatchOutcome) -> Arc<Self> {
        Arc::new(Self {
            found,
            fetched: Mutex::new(Vec::new()),
            searched: AtomicUsize::new(0),
        })
    }

    fn fetched(&self) -> Vec<(String, Audio)> {
        self.fetched
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl Fetching for Scripted {
    fn find<'a>(&'a self, _song: &'a WantedSong) -> BoxFuture<'a, MatchOutcome> {
        self.searched.fetch_add(1, Ordering::SeqCst);
        Box::pin(async { self.found.clone() })
    }

    fn fetch<'a>(
        &'a self,
        url: &'a str,
        audio: Audio,
        music_root: &'a Path,
    ) -> BoxFuture<'a, Result<Got, YoutubeError>> {
        self.fetched
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((url.to_owned(), audio));
        Box::pin(async move {
            let folder = ScratchFolder::new(music_root)?;
            let file = folder.path().join("audio.opus");
            make_opus(&file).map_err(|error| YoutubeError::YtDlp(error.to_string()))?;
            Ok(Got::new(file, Some(Format::Opus), folder))
        })
    }
}

fn candidate() -> Candidate {
    Candidate {
        video_id: "vid1".to_owned(),
        title: "Title".to_owned(),
        artists: vec!["Band".to_owned()],
        album: Some("Record".to_owned()),
        duration: Some(Duration::from_secs(200)),
    }
}

#[tokio::test]
async fn the_search_route_matches_then_fetches_the_match_as_opus_and_lands_it_tagged() -> TestResult
{
    let root = tempfile::tempdir()?;
    let cfg = config(root.path());
    let youtube = Scripted::new(MatchOutcome::Matched(candidate()));
    let intake = Intake::new(cfg.clone(), Arc::clone(&youtube) as Arc<dyn Fetching>);
    let outcome = intake
        .take(&claimed(Route::Search))
        .await
        .map_err(|info| info.message)?;
    let landed = Place::of(&Library::mine(&cfg), &song()).path(Format::Opus);
    assert_eq!(
        outcome,
        DownloadOutcome::Landed {
            path: landed.clone(),
            format: Format::Opus,
            has_cover: false,
        }
    );
    assert_eq!(
        youtube.fetched(),
        [(
            "https://music.youtube.com/watch?v=vid1".to_owned(),
            Audio::Opus
        )]
    );
    let tags = sdl_library::tags::read(&landed)?;
    assert_eq!(tags.song_id, Some(SongId("id-1".to_owned())));
    assert_eq!(tags.title.as_deref(), Some("Title"));
    assert!(
        !root.path().join(".sdl-tmp").exists(),
        "the scratch area was left behind"
    );
    Ok(())
}

#[tokio::test]
async fn the_link_route_fetches_that_address_as_opus_without_searching() -> TestResult {
    let root = tempfile::tempdir()?;
    let cfg = config(root.path());
    let youtube = Scripted::new(MatchOutcome::Failed("never asked".to_owned()));
    let intake = Intake::new(cfg.clone(), Arc::clone(&youtube) as Arc<dyn Fetching>);
    let url = "https://music.youtube.com/watch?v=direct".to_owned();
    let outcome = intake
        .take(&claimed(Route::Link { url: url.clone() }))
        .await
        .map_err(|info| info.message)?;
    assert!(
        matches!(
            outcome,
            DownloadOutcome::Landed {
                format: Format::Opus,
                ..
            }
        ),
        "{outcome:?}"
    );
    assert_eq!(youtube.fetched(), [(url, Audio::Opus)]);
    assert_eq!(youtube.searched.load(Ordering::SeqCst), 0);
    Ok(())
}

#[tokio::test]
async fn the_link_audio_route_takes_the_links_audio_as_served() -> TestResult {
    let root = tempfile::tempdir()?;
    let cfg = config(root.path());
    let youtube = Scripted::new(MatchOutcome::Failed("never asked".to_owned()));
    let intake = Intake::new(cfg.clone(), Arc::clone(&youtube) as Arc<dyn Fetching>);
    let url = "https://soundcloud.com/band/title".to_owned();
    let outcome = intake
        .take(&claimed(Route::LinkAudio { url: url.clone() }))
        .await
        .map_err(|info| info.message)?;
    assert!(
        matches!(outcome, DownloadOutcome::Landed { .. }),
        "{outcome:?}"
    );
    assert_eq!(youtube.fetched(), [(url, Audio::AsServed)]);
    assert_eq!(youtube.searched.load(Ordering::SeqCst), 0);
    Ok(())
}

#[tokio::test]
async fn audio_of_a_kind_the_library_does_not_hold_becomes_opus() -> TestResult {
    struct Flac;
    impl Fetching for Flac {
        fn find<'a>(&'a self, _song: &'a WantedSong) -> BoxFuture<'a, MatchOutcome> {
            Box::pin(async { MatchOutcome::Failed("never asked".to_owned()) })
        }

        fn fetch<'a>(
            &'a self,
            _url: &'a str,
            _audio: Audio,
            music_root: &'a Path,
        ) -> BoxFuture<'a, Result<Got, YoutubeError>> {
            Box::pin(async move {
                let folder = ScratchFolder::new(music_root)?;
                let file = folder.path().join("audio.flac");
                let made = std::process::Command::new("ffmpeg")
                    .args([
                        "-v",
                        "error",
                        "-f",
                        "lavfi",
                        "-i",
                        "sine=frequency=440:duration=1",
                    ])
                    .arg("-y")
                    .arg(&file)
                    .status()?;
                assert!(made.success());
                Ok(Got::new(file, None, folder))
            })
        }
    }
    let root = tempfile::tempdir()?;
    let cfg = config(root.path());
    let intake = Intake::new(cfg.clone(), Arc::new(Flac));
    let outcome = intake
        .take(&claimed(Route::LinkAudio {
            url: "https://example.org/a.flac".to_owned(),
        }))
        .await
        .map_err(|info| info.message)?;
    let landed = Place::of(&Library::mine(&cfg), &song()).path(Format::Opus);
    assert_eq!(
        outcome,
        DownloadOutcome::Landed {
            path: landed.clone(),
            format: Format::Opus,
            has_cover: false,
        }
    );
    assert_eq!(
        sdl_library::tags::read(&landed)?.title.as_deref(),
        Some("Title")
    );
    Ok(())
}

#[tokio::test]
async fn the_file_route_copies_the_file_adds_the_id_alone_and_lands_it() -> TestResult {
    let root = tempfile::tempdir()?;
    let player = tempfile::tempdir()?;
    let cfg = config(root.path());
    let file = player.path().join("Own.opus");
    let made = std::process::Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=1",
        ])
        .args(["-metadata", "title=Its own title", "-c:a", "libopus", "-y"])
        .arg(&file)
        .status()?;
    assert!(made.success());
    let intake = Intake::new(cfg.clone(), Arc::new(Asked::default()));
    let outcome = intake
        .take(&claimed(Route::File { path: file.clone() }))
        .await
        .map_err(|info| info.message)?;
    let landed = Place::of(&Library::mine(&cfg), &song()).path(Format::Opus);
    assert!(
        matches!(&outcome, DownloadOutcome::Landed { path, format: Format::Opus, .. } if *path == landed),
        "{outcome:?}"
    );
    let tags = sdl_library::tags::read(&landed)?;
    assert_eq!(tags.song_id, Some(SongId("id-1".to_owned())));
    assert_eq!(tags.title.as_deref(), Some("Its own title"));
    assert_eq!(sdl_library::tags::read(&file)?.song_id, None);
    Ok(())
}

#[tokio::test]
async fn a_file_that_is_gone_is_a_failed_song_in_plain_words() -> TestResult {
    let root = tempfile::tempdir()?;
    let gone = root.path().join("player").join("Gone.opus");
    let intake = Intake::new(config(root.path()), Arc::new(Asked::default()));
    let outcome = intake
        .take(&claimed(Route::File { path: gone.clone() }))
        .await
        .map_err(|info| info.message)?;
    let DownloadOutcome::Failed { reason } = outcome else {
        return Err(format!("expected a failed song, got {outcome:?}").into());
    };
    assert!(
        reason.starts_with(&format!("{} could not be read", gone.display())),
        "{reason}"
    );
    assert!(reason.contains("plugged in"), "{reason}");
    Ok(())
}

#[tokio::test]
async fn no_candidate_that_passes_is_held_with_the_candidates_and_the_reason() -> TestResult {
    let youtube = Scripted::new(MatchOutcome::Held {
        candidates: vec![candidate()],
        reason: "No result matched the title and the duration.".to_owned(),
    });
    let root = tempfile::tempdir()?;
    let intake = Intake::new(
        config(root.path()),
        Arc::clone(&youtube) as Arc<dyn Fetching>,
    );
    let outcome = intake
        .take(&claimed(Route::Search))
        .await
        .map_err(|info| info.message)?;
    assert_eq!(
        outcome,
        DownloadOutcome::Held {
            candidates: vec![candidate()],
            reason: "No result matched the title and the duration.".to_owned(),
        }
    );
    assert_eq!(youtube.fetched(), Vec::<(String, Audio)>::new());
    Ok(())
}

#[tokio::test]
async fn a_search_that_fails_is_a_failed_song_in_plain_words() -> TestResult {
    let youtube = Scripted::new(MatchOutcome::Failed(
        "YouTube Music search failed: the network is down".to_owned(),
    ));
    let root = tempfile::tempdir()?;
    let intake = Intake::new(
        config(root.path()),
        Arc::clone(&youtube) as Arc<dyn Fetching>,
    );
    let outcome = intake
        .take(&claimed(Route::Search))
        .await
        .map_err(|info| info.message)?;
    assert_eq!(
        outcome,
        DownloadOutcome::Failed {
            reason: "YouTube Music search failed: the network is down. Check the internet connection, then try again."
                .to_owned()
        }
    );
    Ok(())
}

#[tokio::test]
async fn a_missing_yt_dlp_ends_the_stage_instead_of_failing_one_song() -> TestResult {
    struct NoYtDlp;
    impl Fetching for NoYtDlp {
        fn find<'a>(&'a self, _song: &'a WantedSong) -> BoxFuture<'a, MatchOutcome> {
            Box::pin(async { MatchOutcome::Matched(candidate()) })
        }

        fn fetch<'a>(
            &'a self,
            _url: &'a str,
            _audio: Audio,
            _music_root: &'a Path,
        ) -> BoxFuture<'a, Result<Got, YoutubeError>> {
            Box::pin(async { Err(YoutubeError::YtDlpNotFound) })
        }
    }
    let root = tempfile::tempdir()?;
    let intake = Intake::new(config(root.path()), Arc::new(NoYtDlp));
    let ended = intake.take(&claimed(Route::Search)).await;
    assert_eq!(
        ended.err().map(|info| info.message),
        Some("yt-dlp was not found on PATH".to_owned())
    );
    Ok(())
}
