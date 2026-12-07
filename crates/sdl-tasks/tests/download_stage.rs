//! The download stage over a store in memory, with a plain function as the job (F11).

use std::num::NonZeroUsize;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use sdl_core::{
    Config, DownloadOutcome, Entry, ErrorInfo, Format, LibraryId, Page, Route, SongSource, Source,
    SourceId, SourceKind, WantedSong,
};
use sdl_store::{Session, Store};
use sdl_tasks::queues::DownloadQueue;
use sdl_tasks::stage::run;
use tokio::sync::Notify;

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn config(root: &std::path::Path) -> Config {
    Config {
        client_id: "id".to_owned(),
        music_root: root.to_path_buf(),
        my_library: "Me".to_owned(),
        download_jobs: NonZeroUsize::MIN,
        animations: true,
    }
}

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

/// A store holding the owner's library with Liked Songs naming the three songs, oldest first.
fn store_with_three_songs() -> Result<Store, Box<dyn std::error::Error>> {
    let store = Store::open_in_memory()?;
    store.save_library(&LibraryId::Own, "Me")?;
    store.set_session(Session::LibrariesFound(vec![LibraryId::Own]))?;
    let liked = Source {
        id: SourceId("liked-songs".to_owned()),
        kind: SourceKind::Liked,
        name: "Liked Songs".to_owned(),
        address: None,
    };
    let mut listing = store.begin_listing(&LibraryId::Own, &liked)?;
    listing.add_page(&Page {
        entries: [("s1", "A"), ("s2", "B"), ("s3", "C")]
            .into_iter()
            .map(|(id, title)| Entry::Wanted {
                song: Box::new(song(id, title)),
                route: Route::Search,
            })
            .collect(),
        unreadable: 0,
    })?;
    listing.finish(1)?;
    Ok(store)
}

#[tokio::test]
async fn wanted_songs_are_claimed_oldest_first_and_settled_as_the_job_answered() -> TestResult {
    let root = tempfile::tempdir()?;
    let store = store_with_three_songs()?;
    let changed = Arc::new(Notify::new());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let job = {
        let seen = Arc::clone(&seen);
        move |claimed: sdl_core::Claimed| {
            let seen = Arc::clone(&seen);
            async move {
                let title = claimed.song.title.clone();
                seen.lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push(title.clone());
                Ok::<_, ErrorInfo>(match title.as_str() {
                    "A" => DownloadOutcome::Landed {
                        path: "/music/Me/Band/Record/A.opus".into(),
                        format: Format::Opus,
                        has_cover: true,
                    },
                    "B" => DownloadOutcome::Held {
                        candidates: Vec::new(),
                        reason: "No match".to_owned(),
                    },
                    _ => DownloadOutcome::Failed {
                        reason: "yt-dlp failed".to_owned(),
                    },
                })
            }
        }
    };
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
    let stage = run(
        Arc::new(DownloadQueue::new(
            store.clone(),
            Arc::clone(&changed),
            Arc::new(config(root.path())),
        )),
        job,
        1,
    );
    let counts = tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            let notified = changed.notified();
            let read = store.state(&LibraryId::Own, now)?;
            if read.sources.counts.queued == 0 {
                return Ok::<_, sdl_store::StoreError>(read);
            }
            notified.await;
        }
    })
    .await??;
    stage.abort().await.map_err(|info| info.message)?;
    assert_eq!(
        *seen.lock().unwrap_or_else(PoisonError::into_inner),
        ["A", "B", "C"]
    );
    assert_eq!(
        (
            counts.sources.counts.downloaded,
            counts.sources.counts.held,
            counts.sources.counts.failed
        ),
        (1, 1, 1)
    );
    assert_eq!(counts.sources.finished.in_last_five_minutes(), 1);
    Ok(())
}

#[tokio::test]
async fn a_playlist_file_is_rewritten_when_one_of_its_songs_lands_with_the_real_extension()
-> TestResult {
    let root = tempfile::tempdir()?;
    let store = store_with_three_songs()?;
    let changed = Arc::new(Notify::new());
    let job = |claimed: sdl_core::Claimed| async move {
        Ok::<_, ErrorInfo>(if claimed.song.title == "A" {
            DownloadOutcome::Landed {
                path: "/music/Me/Band/Record/A.m4a".into(),
                format: Format::M4a,
                has_cover: false,
            }
        } else {
            DownloadOutcome::Failed {
                reason: "no".to_owned(),
            }
        })
    };
    let queue = DownloadQueue::new(
        store.clone(),
        Arc::clone(&changed),
        Arc::new(config(root.path())),
    );
    let stage = run(Arc::new(queue), job, 1);
    let file = root.path().join("Me").join("Liked Songs.m3u8");
    let expected = "#EXTM3U\n#PLAYLIST:Liked Songs\nBand/Record/A.m4a\nBand/Record/B.opus\nBand/Record/C.opus\n";
    let waiting = async {
        loop {
            if std::fs::read_to_string(&file).is_ok_and(|text| text == expected) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(2), waiting)
        .await
        .map_err(|_| {
            format!(
                "the playlist never read as expected: {:?}",
                std::fs::read_to_string(&file)
            )
        })?;
    stage.abort().await.map_err(|info| info.message)?;
    Ok(())
}
