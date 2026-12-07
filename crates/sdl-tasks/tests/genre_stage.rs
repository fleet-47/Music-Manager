//! The genre stage over a store in memory, with a plain function as *enrich* (F6, F11).

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use futures::future::BoxFuture;
use sdl_core::{
    Claimed, DownloadOutcome, Entry, Format, GenreOutcome, LibraryId, Page, Route, SongSource,
    Source, SourceId, SourceKind, Stage, WantedSong,
};
use sdl_store::{Session, Store};
use sdl_tasks::queues::{Enrich, GenreQueue, genre_job};
use sdl_tasks::stage::run;
use tokio::sync::Notify;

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

/// A store holding one downloaded song waiting for its genre.
fn store_with_a_downloaded_song() -> Result<Store, Box<dyn std::error::Error>> {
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
        entries: vec![Entry::Wanted {
            song: Box::new(song("s1", "A")),
            route: Route::Search,
        }],
        unreadable: 0,
    })?;
    listing.finish(1)?;
    for claimed in store.claim(Stage::Download, 1)? {
        store.settle_download(
            &claimed.id,
            &DownloadOutcome::Landed {
                path: "/music/Me/Band/Record/A.opus".into(),
                format: Format::Opus,
                has_cover: false,
            },
            2,
        )?;
    }
    Ok(store)
}

#[tokio::test]
async fn the_genre_stage_enriches_one_song_at_a_time_and_waits_after_try_later() -> TestResult {
    let store = store_with_a_downloaded_song()?;
    let changed = Arc::new(Notify::new());
    let calls: Arc<Mutex<Vec<(Instant, std::path::PathBuf)>>> = Arc::default();
    let attempts = Arc::new(AtomicUsize::new(0));
    let enrich: Enrich = {
        let (calls, attempts) = (Arc::clone(&calls), Arc::clone(&attempts));
        Arc::new(
            move |_claimed: Claimed, file| -> BoxFuture<'static, GenreOutcome> {
                let (calls, attempts) = (Arc::clone(&calls), Arc::clone(&attempts));
                Box::pin(async move {
                    calls
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .push((Instant::now(), file));
                    if attempts.fetch_add(1, Ordering::SeqCst) == 0 {
                        GenreOutcome::TryLater
                    } else {
                        GenreOutcome::Found
                    }
                })
            },
        )
    };
    let wait = Duration::from_millis(150);
    let stage = run(
        Arc::new(GenreQueue::new(store.clone(), Arc::clone(&changed))),
        genre_job(enrich, wait),
        1,
    );
    let seen = tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            let notified = changed.notified();
            let read = store.state(&LibraryId::Own, 10)?;
            if read.library.genres.has == 1 {
                return Ok::<_, sdl_store::StoreError>(read);
            }
            notified.await;
        }
    })
    .await??;
    stage.abort().await.map_err(|info| info.message)?;
    let calls = calls.lock().unwrap_or_else(PoisonError::into_inner).clone();
    assert_eq!(calls.len(), 2);
    assert_eq!(
        calls[0].1,
        std::path::PathBuf::from("/music/Me/Band/Record/A.opus")
    );
    assert!(calls[1].0.duration_since(calls[0].0) >= wait);
    assert_eq!(seen.library.genres.waiting, 0);
    Ok(())
}
