//! The runner through its handle: commands in, the state out, with stand-in sources and jobs.

use std::collections::HashMap;
use std::num::NonZeroUsize;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::Duration;

use futures::StreamExt as _;
use futures::future::BoxFuture;
use futures::stream;
use sdl_core::{
    AttentionKind, Command, Config, Destination, DestinationAnswer, DestinationChoice, Device,
    DownloadOutcome, Entry, ErrorInfo, Format, GenreOutcome, ImportChoice, InstallOutcome,
    LibraryId, ListChoice, Page, Pages, PipelineHandle, PlanStatus, PlanSummary, ReviewChoice,
    Route, ScreenHandle, SignInState, SongList, SongSource, Source, SourceId, SourceKind, Stage,
    State, Tool, WantedSong, connect,
};
use sdl_store::{Session, Store};
use sdl_tasks::outside::{Outside, Resumed};
use sdl_tasks::{Jobs, Parts, Runner, Tuning};
use sdl_youtube::{LinkKind, Linked};
use tokio::sync::{Semaphore, watch};

type TestResult = Result<(), Box<dyn std::error::Error>>;

/// What a stand-in was asked, in order.
type CallLog<T> = Arc<Mutex<Vec<T>>>;

fn config(root: &Path) -> Config {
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

fn page(songs: &[(&str, &str)]) -> Page {
    Page {
        entries: songs
            .iter()
            .map(|(id, title)| Entry::Wanted {
                song: Box::new(song(id, title)),
                route: Route::Search,
            })
            .collect(),
        unreadable: 0,
    }
}

/// Waits until the published state satisfies `wanted`.
async fn wait_for(
    screen: &mut ScreenHandle,
    wanted: impl Fn(&State) -> bool,
) -> Result<State, Box<dyn std::error::Error>> {
    let waiting = screen.state.wait_for(|state| wanted(state));
    let state = tokio::time::timeout(Duration::from_secs(3), waiting)
        .await
        .map_err(|_| "the state never became what the test waits for")??;
    Ok(state.clone())
}

/// Waits until the file at `path` holds `text`.
async fn wait_for_text(path: &Path, text: &str) -> TestResult {
    let waiting = async {
        loop {
            if std::fs::read_to_string(path).is_ok_and(|found| found == text) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(3), waiting)
        .await
        .map_err(|_| format!("{} never held the expected text", path.display()))?;
    Ok(())
}

/// A stand-in for the world outside: each Spotify list lists the pages it was given; the second
/// and later pages of a gated list come only after the gate lets them through.
struct Stand {
    lists: HashMap<String, Vec<Result<Page, ErrorInfo>>>,
    gated: Vec<String>,
    gate: Arc<Semaphore>,
    missing: Vec<Tool>,
    missing_after_install: Vec<Tool>,
    missing_calls: Arc<AtomicUsize>,
    install_gate: Option<Arc<Semaphore>>,
    install_result: Result<(), String>,
    eject_gate: Option<Arc<Semaphore>>,
    ejected: Arc<Mutex<Vec<String>>>,
    mount_at: Option<std::path::PathBuf>,
    mounts: Arc<AtomicUsize>,
    resume: Resumed,
    resume_gate: Option<Arc<Semaphore>>,
    sign_in_gate: Option<Arc<Semaphore>>,
    sign_ins_dropped: Arc<AtomicUsize>,
    choices: Vec<ListChoice>,
    lists_fail: Option<ErrorInfo>,
    keychain: Mutex<Option<String>>,
    player_folders: Vec<String>,
    imports: Vec<Page>,
    import_calls: CallLog<(String, Vec<String>, Vec<String>)>,
    links: HashMap<String, (LinkKind, Vec<Page>)>,
    link_calls: CallLog<(String, Vec<String>)>,
    tag_hold: Option<Arc<TagHold>>,
}

impl Stand {
    fn new() -> Self {
        Self {
            lists: HashMap::new(),
            gated: Vec::new(),
            gate: Arc::new(Semaphore::new(0)),
            missing: Vec::new(),
            missing_after_install: Vec::new(),
            missing_calls: Arc::default(),
            install_gate: None,
            install_result: Ok(()),
            eject_gate: None,
            ejected: Arc::default(),
            mount_at: None,
            mounts: Arc::default(),
            resume: Resumed::SignedIn,
            resume_gate: None,
            sign_in_gate: None,
            sign_ins_dropped: Arc::default(),
            choices: Vec::new(),
            lists_fail: None,
            keychain: Mutex::new(None),
            player_folders: Vec::new(),
            imports: Vec::new(),
            import_calls: Arc::default(),
            links: HashMap::new(),
            link_calls: Arc::default(),
            tag_hold: None,
        }
    }

    /// The stored sign-in answers `resume` once the gate lets it; the browser sign-in waits for
    /// its own gate.
    fn signing_in(mut self, resume: Resumed) -> Self {
        self.resume = resume;
        self.resume_gate = Some(Arc::new(Semaphore::new(0)));
        self.sign_in_gate = Some(Arc::new(Semaphore::new(0)));
        self
    }

    fn choices(mut self, choices: Vec<ListChoice>) -> Self {
        self.choices = choices;
        self
    }

    fn import(mut self, pages: Vec<Page>) -> Self {
        self.imports = pages;
        self
    }

    fn link(mut self, url: &str, kind: LinkKind, pages: Vec<Page>) -> Self {
        self.links.insert(url.to_owned(), (kind, pages));
        self
    }

    fn list(mut self, id: &str, pages: Vec<Result<Page, ErrorInfo>>) -> Self {
        self.lists.insert(id.to_owned(), pages);
        self
    }

    fn gated(mut self, id: &str) -> Self {
        self.gated.push(id.to_owned());
        self
    }

    /// The start-up reconcile waits at its first tag read until the hold is opened. The hold is
    /// handed to the scan's tag seam when the runner is started.
    fn holding_reconcile(mut self, hold: &Arc<TagHold>) -> Self {
        self.tag_hold = Some(Arc::clone(hold));
        self
    }
}

/// Opens its hold when dropped, so a failed test cannot leave a blocked thread behind that the
/// runtime would wait for.
struct Release(Arc<TagHold>);

impl Drop for Release {
    fn drop(&mut self) {
        self.0.open();
    }
}

/// Holds the reconcile's tag reads.
#[derive(Default)]
struct TagHold {
    open: Mutex<bool>,
    opened: Condvar,
    entered: AtomicUsize,
    left: AtomicUsize,
}

impl TagHold {
    fn open(&self) {
        *self.open.lock().unwrap_or_else(PoisonError::into_inner) = true;
        self.opened.notify_all();
    }

    fn wait(&self) {
        self.entered.fetch_add(1, Ordering::SeqCst);
        let mut open = self.open.lock().unwrap_or_else(PoisonError::into_inner);
        while !*open {
            open = self
                .opened
                .wait(open)
                .unwrap_or_else(PoisonError::into_inner);
        }
        drop(open);
        self.left.fetch_add(1, Ordering::SeqCst);
    }

    /// Waits until the reconcile is inside a tag read.
    async fn reached(&self) -> TestResult {
        let waiting = async {
            while self.entered.load(Ordering::SeqCst) == 0 {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        };
        tokio::time::timeout(Duration::from_secs(3), waiting)
            .await
            .map_err(|_| "the reconcile never reached a tag read")?;
        Ok(())
    }
}

impl Outside for Stand {
    fn resume_sign_in(&self) -> BoxFuture<'_, Result<Resumed, ErrorInfo>> {
        Box::pin(async {
            if let Some(gate) = &self.resume_gate
                && let Ok(permit) = gate.acquire().await
            {
                permit.forget();
            }
            Ok(self.resume)
        })
    }

    fn begin_sign_in(&self) -> BoxFuture<'_, Result<(), ErrorInfo>> {
        Box::pin(async { Ok(()) })
    }

    fn finish_sign_in(&self) -> BoxFuture<'_, Result<(), ErrorInfo>> {
        Box::pin(async {
            if let Some(gate) = &self.sign_in_gate
                && let Ok(permit) = gate.acquire().await
            {
                permit.forget();
            }
            Ok(())
        })
    }

    fn drop_sign_in(&self) {
        self.sign_ins_dropped.fetch_add(1, Ordering::SeqCst);
    }

    fn lists(&self) -> BoxFuture<'_, Result<Vec<ListChoice>, ErrorInfo>> {
        Box::pin(async {
            match &self.lists_fail {
                Some(info) => Err(info.clone()),
                None => Ok(self.choices.clone()),
            }
        })
    }

    fn keychain_problem(&self) -> Option<String> {
        self.keychain
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }

    fn folders<'a>(&'a self, _player: &'a Device) -> BoxFuture<'a, Result<Vec<String>, ErrorInfo>> {
        Box::pin(async { Ok(self.player_folders.clone()) })
    }

    fn mount<'a>(&'a self, player: &'a Device) -> BoxFuture<'a, Result<Device, ErrorInfo>> {
        self.mounts.fetch_add(1, Ordering::SeqCst);
        Box::pin(async move {
            Ok(Device {
                mount_point: self.mount_at.clone().unwrap_or_default(),
                not_mounted: None,
                ..player.clone()
            })
        })
    }

    fn eject<'a>(&'a self, player: &'a Device) -> BoxFuture<'a, Result<(), ErrorInfo>> {
        Box::pin(async move {
            if let Some(gate) = &self.eject_gate
                && let Ok(permit) = gate.acquire().await
            {
                permit.forget();
            }
            self.ejected
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(player.name.clone());
            Ok(())
        })
    }

    fn missing_tools(&self) -> Vec<Tool> {
        if self.missing_calls.fetch_add(1, Ordering::SeqCst) == 0 {
            self.missing.clone()
        } else {
            self.missing_after_install.clone()
        }
    }

    fn install_tools<'a>(&'a self, _tools: &'a [Tool]) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async {
            if let Some(gate) = &self.install_gate
                && let Ok(permit) = gate.acquire().await
            {
                permit.forget();
            }
            self.install_result.clone()
        })
    }

    fn import_pages(&self, player: Device, folders: Vec<String>, delivered: Vec<String>) -> Pages {
        self.import_calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((player.id().to_owned(), folders, delivered));
        stream::iter(self.imports.clone().into_iter().map(Ok)).boxed()
    }

    fn link<'a>(
        &'a self,
        url: &'a str,
        delivered: Vec<String>,
    ) -> BoxFuture<'a, Result<Linked, ErrorInfo>> {
        self.link_calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((url.to_owned(), delivered));
        Box::pin(async move {
            let (kind, pages) = self.links.get(url).cloned().ok_or_else(|| ErrorInfo {
                message: format!("{url} could not be read"),
                advice: "Check the link and try again.".to_owned(),
            })?;
            Ok(Linked {
                kind,
                pages: stream::iter(pages.into_iter().map(Ok)).boxed(),
            })
        })
    }

    fn spotify_pages(&self, list: ListChoice) -> Pages {
        let gate = Arc::clone(&self.gate);
        let gated = self.gated.contains(&list.id);
        let pages = self.lists.get(&list.id).cloned().unwrap_or_default();
        stream::iter(pages.into_iter().enumerate())
            .then(move |(index, page)| {
                let gate = Arc::clone(&gate);
                async move {
                    if gated
                        && index > 0
                        && let Ok(permit) = gate.acquire().await
                    {
                        permit.forget();
                    }
                    page
                }
            })
            .boxed()
    }
}

/// The stand-in jobs: a download never answers, so a song claimed stays wanted and in hand; a
/// genre is always found.
fn jobs() -> Jobs {
    Jobs {
        download: Arc::new(|_claimed| Box::pin(std::future::pending())),
        enrich: Arc::new(|_claimed, _file| Box::pin(async { GenreOutcome::Found })),
    }
}

/// Stand-in jobs that count the songs the download stage hands them, and never answer.
fn counting_jobs(downloads: &Arc<AtomicUsize>) -> Jobs {
    let downloads = Arc::clone(downloads);
    Jobs {
        download: Arc::new(move |_claimed| {
            downloads.fetch_add(1, Ordering::SeqCst);
            Box::pin(std::future::pending())
        }),
        ..jobs()
    }
}

async fn start(
    root: &Path,
    stand: Stand,
) -> Result<(Runner, ScreenHandle, Store), Box<dyn std::error::Error>> {
    start_with(root, Store::open_in_memory()?, None, stand).await
}

async fn start_with(
    root: &Path,
    store: Store,
    config_dir: Option<&Path>,
    stand: Stand,
) -> Result<(Runner, ScreenHandle, Store), Box<dyn std::error::Error>> {
    start_full(root, store, config_dir, stand, jobs()).await
}

async fn start_full(
    root: &Path,
    store: Store,
    config_dir: Option<&Path>,
    stand: Stand,
    jobs: Jobs,
) -> Result<(Runner, ScreenHandle, Store), Box<dyn std::error::Error>> {
    start_tuned(root, store, config_dir, stand, jobs, Tuning::default()).await
}

async fn start_tuned(
    root: &Path,
    store: Store,
    config_dir: Option<&Path>,
    stand: Stand,
    jobs: Jobs,
    tuning: Tuning,
) -> Result<(Runner, ScreenHandle, Store), Box<dyn std::error::Error>> {
    start_world(root, store, config_dir, stand, jobs, tuning, None).await
}

async fn start_world(
    root: &Path,
    store: Store,
    config_dir: Option<&Path>,
    stand: Stand,
    jobs: Jobs,
    tuning: Tuning,
    players: Option<watch::Receiver<Arc<[Device]>>>,
) -> Result<(Runner, ScreenHandle, Store), Box<dyn std::error::Error>> {
    let (screen, pipeline): (ScreenHandle, PipelineHandle) = connect();
    let hold = stand.tag_hold.clone();
    let mut parts = Parts::new(config(root), store.clone(), Arc::new(stand));
    // The scan's tag reads wait at the hold, when there is one, then read the file.
    parts.read_tags = Arc::new(move |path| {
        if let Some(hold) = &hold {
            hold.wait();
        }
        sdl_tasks::read_tags(path)
    });
    parts.jobs = jobs;
    parts.tuning = tuning;
    if let Some(players) = players {
        parts.players = players;
    }
    parts.config_dir = config_dir.map(Path::to_path_buf);
    Ok((Runner::start(parts, pipeline).await?, screen, store))
}

/// One second of real Opus audio tagged with a title, artist and album, made with `ffmpeg`.
fn make_tagged_opus(path: &Path, title: &str) -> TestResult {
    std::fs::create_dir_all(path.parent().ok_or("no folder")?)?;
    let made = std::process::Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=1",
        ])
        .args([
            "-metadata",
            &format!("title={title}"),
            "-metadata",
            "artist=Band",
        ])
        .args(["-metadata", "album=Record", "-c:a", "libopus", "-y"])
        .arg(path)
        .status()?;
    assert!(made.success());
    Ok(())
}

#[tokio::test]
async fn each_page_of_a_source_reaches_the_state_as_it_arrives_and_the_playlist_file_is_written_at_the_end()
-> TestResult {
    let root = tempfile::tempdir()?;
    std::fs::create_dir_all(root.path().join("Me"))?;
    let stand = Stand::new()
        .list(
            "liked-songs",
            vec![
                Ok(page(&[("s1", "A"), ("s2", "B")])),
                Ok(page(&[("s3", "C")])),
            ],
        )
        .gated("liked-songs");
    let gate = Arc::clone(&stand.gate);
    let (_runner, mut screen, _store) = start(root.path(), stand).await?;
    screen.commands.send(Command::StartSourcesSync {
        ticked: vec![SourceId("liked-songs".to_owned())],
        import: None,
    })?;
    wait_for(&mut screen, |state| state.sources.counts.queued == 2).await?;
    assert!(!root.path().join("Me").join("Liked Songs.m3u8").exists());
    gate.add_permits(1);
    let done = wait_for(&mut screen, |state| {
        state.sources.counts.queued == 3
            && state
                .sources
                .lines
                .iter()
                .all(|line| !line.being_listed && line.last_sync.is_some())
    })
    .await?;
    assert_eq!(done.sources.lines.len(), 1);
    wait_for_text(
        &root.path().join("Me").join("Liked Songs.m3u8"),
        "#EXTM3U\n#PLAYLIST:Liked Songs\nBand/Record/A.opus\nBand/Record/B.opus\nBand/Record/C.opus\n",
    )
    .await
}

#[tokio::test]
async fn a_source_that_ends_in_an_error_keeps_what_it_added_drops_nothing_and_the_others_go_on()
-> TestResult {
    let root = tempfile::tempdir()?;
    std::fs::create_dir_all(root.path().join("Me"))?;
    let liked = Source {
        id: SourceId("liked-songs".to_owned()),
        kind: SourceKind::Liked,
        name: "Liked Songs".to_owned(),
        address: None,
    };
    let mix = Source {
        id: SourceId("mix".to_owned()),
        kind: SourceKind::SpotifyPlaylist,
        name: "Mix".to_owned(),
        address: None,
    };
    let stand = Stand::new()
        .list(
            "liked-songs",
            vec![
                Ok(page(&[("s1", "A")])),
                Err(ErrorInfo {
                    message: "Spotify could not be reached or did not answer.".to_owned(),
                    advice: "Try again later.".to_owned(),
                }),
            ],
        )
        .list("mix", vec![Ok(page(&[("m1", "M")]))]);
    let (_runner, mut screen, store) = start(root.path(), stand).await?;
    // Liked Songs named A, B and X in an earlier sync.
    let mut earlier = store.begin_listing(&LibraryId::Own, &liked)?;
    earlier.add_page(&page(&[("s1", "A"), ("s2", "B"), ("sx", "X")]))?;
    earlier.finish(1)?;
    store.set_ticks(&LibraryId::Own, &[liked, mix])?;
    screen.commands.send(Command::StartSourcesSync {
        ticked: vec![
            SourceId("liked-songs".to_owned()),
            SourceId("mix".to_owned()),
        ],
        import: None,
    })?;
    let state = wait_for(&mut screen, |state| {
        !state.notices.is_empty()
            && state
                .sources
                .lines
                .iter()
                .any(|line| line.name == "Mix" && line.counts.queued == 1)
    })
    .await?;
    let line = |name: &str| state.sources.lines.iter().find(|line| line.name == name);
    assert_eq!(line("Liked Songs").map(|line| line.counts.queued), Some(3));
    assert_eq!(
        line("Liked Songs").map(|line| line.being_listed),
        Some(false)
    );
    assert_eq!(
        state
            .notices
            .iter()
            .map(|notice| notice.info.message.as_str())
            .collect::<Vec<_>>(),
        ["Spotify could not be reached or did not answer."]
    );
    Ok(())
}

#[tokio::test]
async fn entries_that_could_not_be_read_are_one_notice_with_their_number_after_the_sync()
-> TestResult {
    let root = tempfile::tempdir()?;
    std::fs::create_dir_all(root.path().join("Me"))?;
    let unreadable = |count| Page {
        unreadable: count,
        ..page(&[])
    };
    let stand = Stand::new().list(
        "liked-songs",
        vec![
            Ok(unreadable(2)),
            Ok(page(&[("s1", "A")])),
            Ok(unreadable(1)),
        ],
    );
    let (_runner, mut screen, _store) = start(root.path(), stand).await?;
    screen.commands.send(Command::StartSourcesSync {
        ticked: vec![SourceId("liked-songs".to_owned())],
        import: None,
    })?;
    let state = wait_for(&mut screen, |state| !state.notices.is_empty()).await?;
    assert_eq!(
        state
            .notices
            .iter()
            .map(|notice| notice.info.message.as_str())
            .collect::<Vec<_>>(),
        ["3 entries could not be read"]
    );
    assert_ne!(state.notices[0].info.advice, "");
    Ok(())
}

#[tokio::test]
async fn a_rate_limit_ends_the_sync_with_a_notice_carrying_the_wait() -> TestResult {
    let root = tempfile::tempdir()?;
    std::fs::create_dir_all(root.path().join("Me"))?;
    let source = |id: &str, kind, name: &str| Source {
        id: SourceId(id.to_owned()),
        kind,
        name: name.to_owned(),
        address: None,
    };
    let limited = ErrorInfo::from(sdl_spotify::SpotifyError::RateLimited {
        retry_after: Some(Duration::from_secs(300)),
    });
    let stand = Stand::new()
        .list(
            "liked-songs",
            vec![Ok(page(&[("s1", "A")])), Err(limited.clone())],
        )
        .list("mix", vec![Ok(page(&[("m1", "M")]))]);
    let (_runner, mut screen, store) = start(root.path(), stand).await?;
    store.set_ticks(
        &LibraryId::Own,
        &[
            source("liked-songs", SourceKind::Liked, "Liked Songs"),
            source("mix", SourceKind::SpotifyPlaylist, "Mix"),
        ],
    )?;
    screen.commands.send(Command::StartSourcesSync {
        ticked: vec![
            SourceId("liked-songs".to_owned()),
            SourceId("mix".to_owned()),
        ],
        import: None,
    })?;
    wait_for(&mut screen, |state| !state.notices.is_empty()).await?;
    tokio::time::sleep(Duration::from_millis(100)).await;
    let state = screen.state.borrow().clone();
    assert_eq!(
        state
            .notices
            .iter()
            .map(|notice| notice.info.clone())
            .collect::<Vec<_>>(),
        std::slice::from_ref(&limited)
    );
    assert_eq!(limited.advice, "Wait 5 min, then sync again.");
    let mix = state.sources.lines.iter().find(|line| line.name == "Mix");
    assert_eq!(
        mix.map(|line| (line.counts.total(), line.last_sync)),
        Some((0, None))
    );
    Ok(())
}

fn link_song(url: &str, title: &str) -> Entry {
    Entry::Wanted {
        song: Box::new(WantedSong {
            source: SongSource::Link {
                item_url: url.to_owned(),
                video_id: String::new(),
            },
            ..song("unused", title)
        }),
        route: Route::Search,
    }
}

#[tokio::test]
async fn a_playlist_link_becomes_a_saved_ticked_source_that_is_listed_again_from_its_address()
-> TestResult {
    let root = tempfile::tempdir()?;
    std::fs::create_dir_all(root.path().join("Me"))?;
    let address = "https://soundcloud.com/band/sets/road-trip";
    let road_trip = Source {
        id: SourceId("road-trip-id".to_owned()),
        kind: SourceKind::LinkPlaylist,
        name: "Road Trip".to_owned(),
        address: Some(address.to_owned()),
    };
    let pages = vec![
        Page {
            entries: vec![link_song("https://soundcloud.com/a/1", "One")],
            unreadable: 0,
        },
        Page {
            entries: vec![link_song("https://soundcloud.com/a/2", "Two")],
            unreadable: 0,
        },
    ];
    let stand = Stand::new().link(address, LinkKind::Playlist(road_trip.clone()), pages);
    let calls = Arc::clone(&stand.link_calls);
    let (_runner, mut screen, store) = start(root.path(), stand).await?;
    screen
        .commands
        .send(Command::AddLinks(vec![address.to_owned()]))?;
    wait_for(&mut screen, |state| {
        state.sources.lines.iter().any(|line| {
            line.name == "Road Trip"
                && line.kind == SourceKind::LinkPlaylist
                && line.counts.queued == 2
        })
    })
    .await?;
    let saved = store.sources(&LibraryId::Own)?;
    assert_eq!(saved.len(), 1);
    assert_eq!(
        (saved[0].ticked, saved[0].source.address.as_deref()),
        (true, Some(address))
    );
    screen.commands.send(Command::StartSourcesSync {
        ticked: vec![road_trip.id],
        import: None,
    })?;
    let listed_again = async {
        loop {
            if calls.lock().unwrap_or_else(PoisonError::into_inner).len() >= 2 {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(3), listed_again).await?;
    let calls = calls.lock().unwrap_or_else(PoisonError::into_inner).clone();
    assert_eq!(
        calls,
        [
            (address.to_owned(), Vec::new()),
            (
                address.to_owned(),
                vec![
                    "https://soundcloud.com/a/1".to_owned(),
                    "https://soundcloud.com/a/2".to_owned()
                ]
            ),
        ]
    );
    Ok(())
}

#[tokio::test]
async fn a_single_links_song_joins_the_libraries_links_source_which_has_no_playlist_file()
-> TestResult {
    let root = tempfile::tempdir()?;
    std::fs::create_dir_all(root.path().join("Me"))?;
    let single = |url: &str, title: &str| Page {
        entries: vec![link_song(url, title)],
        unreadable: 0,
    };
    let stand = Stand::new()
        .link(
            "https://soundcloud.com/a/1",
            LinkKind::Song,
            vec![single("https://soundcloud.com/a/1", "One")],
        )
        .link(
            "https://soundcloud.com/a/2",
            LinkKind::Song,
            vec![single("https://soundcloud.com/a/2", "Two")],
        );
    let (_runner, mut screen, _store) = start(root.path(), stand).await?;
    screen.commands.send(Command::AddLinks(vec![
        "https://soundcloud.com/a/1".to_owned(),
        "https://soundcloud.com/a/2".to_owned(),
    ]))?;
    let state = wait_for(&mut screen, |state| {
        state
            .sources
            .lines
            .iter()
            .any(|line| line.kind == SourceKind::SingleLinks && line.counts.queued == 2)
    })
    .await?;
    assert_eq!(state.sources.lines.len(), 1);
    assert_eq!(state.sources.lines[0].name, "Links");
    let files: Vec<_> = std::fs::read_dir(root.path().join("Me"))?.collect();
    assert!(files.is_empty(), "{files:?}");
    Ok(())
}

fn player() -> Device {
    Device {
        name: "SNOWSKY".to_owned(),
        mount_point: "/Volumes/SNOWSKY".into(),
        volume_uuid: Some("U-1".to_owned()),
        free_bytes: 1_000,
        size_bytes: Some(2_000),
        disk_image: false,
        not_mounted: None,
    }
}

fn player_file(key: &str, title: &str, path: &str) -> Entry {
    Entry::Wanted {
        song: Box::new(WantedSong {
            source: SongSource::File {
                key: key.to_owned(),
            },
            ..song("unused", title)
        }),
        route: Route::File { path: path.into() },
    }
}

#[tokio::test]
async fn an_import_from_a_player_is_a_source_whose_songs_are_wanted_with_the_file_route()
-> TestResult {
    let root = tempfile::tempdir()?;
    std::fs::create_dir_all(root.path().join("Me"))?;
    let stand = Stand::new().import(vec![Page {
        entries: vec![
            player_file(
                "U-1:Music/A/one.opus",
                "One",
                "/Volumes/SNOWSKY/Music/A/one.opus",
            ),
            player_file(
                "U-1:Music/A/two.mp3",
                "Two",
                "/Volumes/SNOWSKY/Music/A/two.mp3",
            ),
        ],
        unreadable: 0,
    }]);
    let calls = Arc::clone(&stand.import_calls);
    let routes_seen: Arc<Mutex<Vec<Route>>> = Arc::default();
    let jobs = Jobs {
        download: {
            let routes_seen = Arc::clone(&routes_seen);
            Arc::new(move |claimed| {
                routes_seen
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push(claimed.route);
                Box::pin(std::future::pending())
            })
        },
        ..jobs()
    };
    let (_runner, mut screen, store) =
        start_full(root.path(), Store::open_in_memory()?, None, stand, jobs).await?;
    let choice = ImportChoice {
        player: player(),
        folders: vec!["Music".to_owned()],
    };
    screen.commands.send(Command::StartSourcesSync {
        ticked: Vec::new(),
        import: Some(choice.clone()),
    })?;
    wait_for(&mut screen, |state| {
        state.sources.lines.iter().any(|line| {
            line.kind == SourceKind::Player && line.name == "SNOWSKY" && line.counts.queued == 2
        })
    })
    .await?;
    // The download stage holds one song at a time: the first is in its hand, the second is
    // claimed here.
    wait_for(&mut screen, |state| state.sources.in_hand.len() == 1).await?;
    let mut routes: Vec<Route> = routes_seen
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    routes.extend(
        store
            .claim(Stage::Download, 10)?
            .into_iter()
            .map(|claimed| claimed.route),
    );
    assert_eq!(
        routes,
        [
            Route::File {
                path: "/Volumes/SNOWSKY/Music/A/one.opus".into()
            },
            Route::File {
                path: "/Volumes/SNOWSKY/Music/A/two.mp3".into()
            },
        ]
    );
    screen.commands.send(Command::StartSourcesSync {
        ticked: Vec::new(),
        import: Some(choice),
    })?;
    let second = async {
        loop {
            if calls.lock().unwrap_or_else(PoisonError::into_inner).len() >= 2 {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(3), second).await?;
    let calls = calls.lock().unwrap_or_else(PoisonError::into_inner).clone();
    assert_eq!(
        calls[1],
        (
            "U-1".to_owned(),
            vec!["Music".to_owned()],
            vec![
                "U-1:Music/A/one.opus".to_owned(),
                "U-1:Music/A/two.mp3".to_owned()
            ]
        )
    );
    Ok(())
}

#[tokio::test]
async fn at_start_the_old_settings_are_imported_the_libraries_saved_and_marked_and_downloads_are_paused()
-> TestResult {
    let root = tempfile::tempdir()?;
    std::fs::create_dir_all(root.path().join("Sam"))?;
    let settings = tempfile::tempdir()?;
    std::fs::write(
        settings.path().join("state.toml"),
        "ticked_lists = [\"liked-songs\"]\n",
    )?;
    let (_runner, mut screen, _store) = start_with(
        root.path(),
        Store::open_in_memory()?,
        Some(settings.path()),
        Stand::new(),
    )
    .await?;
    let state = wait_for(&mut screen, |state| {
        state
            .libraries
            .iter()
            .filter(|library| library.reachable)
            .count()
            == 2
    })
    .await?;
    let names: Vec<(&str, bool, bool)> = state
        .libraries
        .iter()
        .map(|library| {
            (
                library.name.as_str(),
                library.id.is_own(),
                library.reachable,
            )
        })
        .collect();
    assert_eq!(names, [("Me", true, true), ("Sam", false, true)]);
    assert!(root.path().join("Me").is_dir());
    assert!(state.sources.downloads_paused);
    assert!(
        state
            .sources
            .lines
            .iter()
            .any(|line| line.id.0 == "liked-songs")
    );
    assert!(settings.path().join("state.toml.imported").is_file());
    assert!(!settings.path().join("state.toml").exists());
    Ok(())
}

#[tokio::test]
async fn at_start_each_found_library_is_reconciled_with_its_files_and_the_genre_stage_runs()
-> TestResult {
    let root = tempfile::tempdir()?;
    make_tagged_opus(
        &root.path().join("Sam/Band/Record/Existing.opus"),
        "Existing",
    )?;
    let store = Store::open_in_memory()?;
    store.choose_library(&LibraryId::Other("Sam".to_owned()))?;
    let (_runner, mut screen, _store) = start_with(root.path(), store, None, Stand::new()).await?;
    let state = wait_for(&mut screen, |state| state.library.genres.has == 1).await?;
    assert_eq!(state.library.total(), 1);
    let sam = state.libraries.iter().find(|library| library.name == "Sam");
    assert_eq!(sam.map(|library| library.songs), Some(1));
    Ok(())
}

#[tokio::test]
async fn a_library_whose_folder_is_missing_is_not_reconciled_and_a_notice_names_the_folder()
-> TestResult {
    let root = tempfile::tempdir()?;
    let store = Store::open_in_memory()?;
    let ghost = LibraryId::Other("Ghost".to_owned());
    store.save_library(&ghost, "Ghost")?;
    let liked = Source {
        id: SourceId("liked-songs".to_owned()),
        kind: SourceKind::Liked,
        name: "Liked Songs".to_owned(),
        address: None,
    };
    let mut listing = store.begin_listing(&ghost, &liked)?;
    listing.add_page(&page(&[("s1", "A")]))?;
    listing.finish(1)?;
    store.set_session(Session::LibrariesFound(vec![ghost.clone()]))?;
    for claimed in store.claim(Stage::Download, 1)? {
        store.settle_download(
            &claimed.id,
            &sdl_core::DownloadOutcome::Landed {
                path: root.path().join("Ghost/Band/Record/A.opus"),
                format: sdl_core::Format::Opus,
                has_cover: false,
            },
            2,
        )?;
    }
    let (_runner, mut screen, _store) = start_with(root.path(), store, None, Stand::new()).await?;
    let state = wait_for(&mut screen, |state| !state.notices.is_empty()).await?;
    let ghost_summary = state
        .libraries
        .iter()
        .find(|library| library.name == "Ghost");
    assert_eq!(
        ghost_summary.map(|library| (library.songs, library.reachable)),
        Some((1, false))
    );
    assert_eq!(
        state.notices[0].info.message,
        format!("{} was not found", root.path().join("Ghost").display())
    );
    assert!(!root.path().join("Ghost").exists());
    Ok(())
}

#[tokio::test]
async fn nothing_downloads_into_a_library_whose_folder_was_not_found_and_each_try_says_so()
-> TestResult {
    let root = tempfile::tempdir()?;
    let store = Store::open_in_memory()?;
    let ghost = LibraryId::Other("Ghost".to_owned());
    store.save_library(&ghost, "Ghost")?;
    store.choose_library(&ghost)?;
    let liked = Source {
        id: SourceId("liked-songs".to_owned()),
        kind: SourceKind::Liked,
        name: "Liked Songs".to_owned(),
        address: None,
    };
    let mut listing = store.begin_listing(&ghost, &liked)?;
    listing.add_page(&page(&[("s1", "A")]))?;
    listing.finish(1)?;
    let downloads = Arc::new(AtomicUsize::new(0));
    let stand = Stand::new()
        .list("liked-songs", vec![Ok(page(&[("s2", "B")]))])
        .link(
            "https://soundcloud.com/a/1",
            LinkKind::Song,
            vec![Page {
                entries: vec![link_song("https://soundcloud.com/a/1", "One")],
                unreadable: 0,
            }],
        );
    let (_runner, mut screen, _store) =
        start_full(root.path(), store, None, stand, counting_jobs(&downloads)).await?;
    wait_for(&mut screen, |state| state.notices.len() == 1).await?;
    screen.commands.send(Command::StartSourcesSync {
        ticked: vec![SourceId("liked-songs".to_owned())],
        import: None,
    })?;
    screen.commands.send(Command::AddLinks(vec![
        "https://soundcloud.com/a/1".to_owned(),
    ]))?;
    screen.commands.send(Command::ResumeDownloads)?;
    let state = wait_for(&mut screen, |state| state.notices.len() == 4).await?;
    tokio::time::sleep(Duration::from_millis(100)).await;
    let folder = root.path().join("Ghost").display().to_string();
    assert!(
        state
            .notices
            .iter()
            .all(|notice| notice.info.message == format!("{folder} was not found")),
        "{:?}",
        state.notices
    );
    assert_eq!(state.sources.counts.queued, 1);
    assert_eq!(downloads.load(Ordering::SeqCst), 0);
    assert!(!root.path().join("Ghost").exists());
    Ok(())
}

#[tokio::test]
async fn a_sync_or_added_links_start_the_download_stage_and_pause_aborts_it_and_resume_carries_on()
-> TestResult {
    let root = tempfile::tempdir()?;
    std::fs::create_dir_all(root.path().join("Me"))?;
    let downloads = Arc::new(AtomicUsize::new(0));
    let stand = Stand::new()
        .list("liked-songs", vec![Ok(page(&[("s1", "A"), ("s2", "B")]))])
        .link(
            "https://soundcloud.com/a/1",
            LinkKind::Song,
            vec![Page {
                entries: vec![link_song("https://soundcloud.com/a/1", "One")],
                unreadable: 0,
            }],
        );
    let (_runner, mut screen, _store) = start_full(
        root.path(),
        Store::open_in_memory()?,
        None,
        stand,
        counting_jobs(&downloads),
    )
    .await?;
    let state = wait_for(&mut screen, |state| state.sources.downloads_paused).await?;
    assert_eq!(state.sources.in_hand, Vec::<WantedSong>::new());
    screen.commands.send(Command::StartSourcesSync {
        ticked: vec![SourceId("liked-songs".to_owned())],
        import: None,
    })?;
    let state = wait_for(&mut screen, |state| {
        !state.sources.downloads_paused
            && state.sources.in_hand.len() == 1
            && state.sources.counts.queued == 2
    })
    .await?;
    assert_eq!(state.sources.in_hand[0].title, "A");
    screen.commands.send(Command::PauseDownloads)?;
    let state = wait_for(&mut screen, |state| state.sources.downloads_paused).await?;
    assert_eq!(state.sources.in_hand, Vec::<WantedSong>::new());
    assert_eq!(state.sources.counts.queued, 2);
    screen.commands.send(Command::ResumeDownloads)?;
    wait_for(&mut screen, |state| {
        !state.sources.downloads_paused && state.sources.in_hand.len() == 1
    })
    .await?;
    screen.commands.send(Command::PauseDownloads)?;
    wait_for(&mut screen, |state| {
        state.sources.downloads_paused && state.sources.in_hand.is_empty()
    })
    .await?;
    screen.commands.send(Command::AddLinks(vec![
        "https://soundcloud.com/a/1".to_owned(),
    ]))?;
    let state = wait_for(&mut screen, |state| {
        !state.sources.downloads_paused
            && state.sources.in_hand.len() == 1
            && state.sources.counts.queued == 3
    })
    .await?;
    assert_eq!(state.sources.in_hand[0].title, "A");
    Ok(())
}

#[tokio::test]
async fn the_state_is_published_once_a_minute_only_while_a_stage_finished_a_song_lately()
-> TestResult {
    let root = tempfile::tempdir()?;
    std::fs::create_dir_all(root.path().join("Me"))?;
    let landing = Jobs {
        download: {
            let root = root.path().to_path_buf();
            Arc::new(move |_claimed| {
                let path = root.join("Me/Band/Record/A.opus");
                Box::pin(async move {
                    Ok(DownloadOutcome::Landed {
                        path,
                        format: Format::Opus,
                        has_cover: false,
                    })
                })
            })
        },
        ..jobs()
    };
    // "Once a minute" is every 50 ms here.
    let tuning = Tuning {
        republish: Duration::from_millis(50),
        ..Tuning::default()
    };
    let stand = Stand::new().list("liked-songs", vec![Ok(page(&[("s1", "A")]))]);
    let (_runner, mut screen, _store) = start_tuned(
        root.path(),
        Store::open_in_memory()?,
        None,
        stand,
        landing,
        tuning,
    )
    .await?;
    wait_for(&mut screen, |state| state.sources.downloads_paused).await?;
    tokio::time::sleep(Duration::from_millis(300)).await;
    screen.state.borrow_and_update();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(
        !screen.state.has_changed()?,
        "the state was published while nothing had finished"
    );
    screen.commands.send(Command::StartSourcesSync {
        ticked: vec![SourceId("liked-songs".to_owned())],
        import: None,
    })?;
    wait_for(&mut screen, |state| {
        state.sources.finished.in_last_five_minutes() == 1
    })
    .await?;
    tokio::time::sleep(Duration::from_millis(100)).await;
    screen.state.borrow_and_update();
    let mut publishes = 0;
    let counting = async {
        while screen.state.changed().await.is_ok() {
            publishes += 1;
        }
    };
    drop(tokio::time::timeout(Duration::from_millis(400), counting).await);
    assert!(publishes >= 4, "only {publishes} publishes in 400 ms");
    Ok(())
}

#[tokio::test]
async fn choosing_a_library_is_remembered_and_the_state_follows_it() -> TestResult {
    let root = tempfile::tempdir()?;
    std::fs::create_dir_all(root.path().join("Sam"))?;
    let (_runner, mut screen, store) = start(root.path(), Stand::new()).await?;
    let sam = LibraryId::Other("Sam".to_owned());
    wait_for(&mut screen, |state| state.libraries.len() == 2).await?;
    screen.commands.send(Command::ChooseLibrary(sam.clone()))?;
    wait_for(&mut screen, |state| state.chosen == sam).await?;
    assert_eq!(store.chosen_library()?, sam);
    Ok(())
}

#[tokio::test]
async fn making_a_library_creates_its_safe_folder_and_the_state_lists_it_though_it_is_empty()
-> TestResult {
    let root = tempfile::tempdir()?;
    let (_runner, mut screen, _store) = start(root.path(), Stand::new()).await?;
    wait_for(&mut screen, |state| state.libraries.len() == 1).await?;
    screen
        .commands
        .send(Command::MakeLibrary("S:am?".to_owned()))?;
    // The library's row and its "found" mark are two writes, and a read can fall between them.
    let state = wait_for(&mut screen, |state| {
        state.libraries.len() == 2 && state.libraries.iter().all(|library| library.reachable)
    })
    .await?;
    assert!(root.path().join("Sam").is_dir());
    let sam = state.libraries.iter().find(|library| library.name == "Sam");
    assert_eq!(
        sam.map(|library| (library.id.clone(), library.songs, library.reachable)),
        Some((LibraryId::Other("Sam".to_owned()), 0, true))
    );
    screen
        .commands
        .send(Command::MakeLibrary("sam".to_owned()))?;
    let state = wait_for(&mut screen, |state| !state.notices.is_empty()).await?;
    assert_eq!(
        state.notices[0].info.message,
        "A library named Sam already exists. Choose another name."
    );
    Ok(())
}

fn choice(id: &str, name: &str, count: usize) -> ListChoice {
    ListChoice {
        name: name.to_owned(),
        id: id.to_owned(),
        count,
    }
}

#[tokio::test]
async fn opening_the_sources_form_checks_the_stored_sign_in_then_needs_the_browser_then_lists()
-> TestResult {
    let root = tempfile::tempdir()?;
    let stand = Stand::new()
        .signing_in(Resumed::BrowserNeeded)
        .choices(vec![
            choice("liked-songs", "Liked Songs", 5),
            choice("pl1", "Mix", 2),
        ]);
    let (resume_gate, sign_in_gate) = (stand.resume_gate.clone(), stand.sign_in_gate.clone());
    let (_runner, mut screen, store) = start(root.path(), stand).await?;
    // A saved link playlist with two songs is offered beside the Spotify lists.
    let road_trip = Source {
        id: SourceId("road-trip-id".to_owned()),
        kind: SourceKind::LinkPlaylist,
        name: "Road Trip".to_owned(),
        address: Some("https://soundcloud.com/band/sets/road-trip".to_owned()),
    };
    let mut listing = store.begin_listing(&LibraryId::Own, &road_trip)?;
    listing.add_page(&Page {
        entries: vec![
            link_song("https://soundcloud.com/a/1", "One"),
            link_song("https://soundcloud.com/a/2", "Two"),
        ],
        unreadable: 0,
    })?;
    listing.finish(1)?;
    screen.commands.send(Command::OpenSources)?;
    wait_for(&mut screen, |state| {
        state
            .sources_form
            .as_ref()
            .is_some_and(|form| form.sign_in == SignInState::Checking)
    })
    .await?;
    resume_gate.ok_or("no gate")?.add_permits(1);
    wait_for(&mut screen, |state| {
        state
            .sources_form
            .as_ref()
            .is_some_and(|form| form.sign_in == SignInState::NeedsBrowser)
    })
    .await?;
    screen.commands.send(Command::ContinueSignIn)?;
    wait_for(&mut screen, |state| {
        state
            .sources_form
            .as_ref()
            .is_some_and(|form| form.sign_in == SignInState::WaitingForBrowser)
    })
    .await?;
    sign_in_gate.ok_or("no gate")?.add_permits(1);
    let state = wait_for(&mut screen, |state| {
        state
            .sources_form
            .as_ref()
            .is_some_and(|form| form.sign_in == SignInState::SignedIn && !form.lists.is_empty())
    })
    .await?;
    let form = state.sources_form.ok_or("no form")?;
    assert_eq!(
        form.lists.to_vec(),
        [
            choice("liked-songs", "Liked Songs", 5),
            choice("pl1", "Mix", 2),
            choice("road-trip-id", "Road Trip", 2),
        ]
    );
    Ok(())
}

#[tokio::test]
async fn choosing_an_import_player_puts_its_folders_in_the_form_and_closing_the_form_clears_it()
-> TestResult {
    let root = tempfile::tempdir()?;
    let mut stand = Stand::new().choices(vec![choice("liked-songs", "Liked Songs", 5)]);
    stand.player_folders = vec!["Music".to_owned(), "Podcasts".to_owned()];
    let dropped = Arc::clone(&stand.sign_ins_dropped);
    let (_runner, mut screen, _store) = start(root.path(), stand).await?;
    screen.commands.send(Command::OpenSources)?;
    wait_for(&mut screen, |state| {
        state
            .sources_form
            .as_ref()
            .is_some_and(|form| !form.lists.is_empty())
    })
    .await?;
    screen
        .commands
        .send(Command::ChooseImportPlayer(Some(player())))?;
    let state = wait_for(&mut screen, |state| {
        state
            .sources_form
            .as_ref()
            .is_some_and(|form| !form.folders.is_empty())
    })
    .await?;
    assert_eq!(
        state.sources_form.map(|form| form.folders.to_vec()),
        Some(vec!["Music".to_owned(), "Podcasts".to_owned()])
    );
    screen.commands.send(Command::CloseSources)?;
    wait_for(&mut screen, |state| state.sources_form.is_none()).await?;
    assert_eq!(dropped.load(Ordering::SeqCst), 1);
    Ok(())
}

#[tokio::test]
async fn cancelling_while_the_browser_is_waited_for_drops_the_sign_in_and_clears_the_form()
-> TestResult {
    let root = tempfile::tempdir()?;
    let stand = Stand::new().signing_in(Resumed::BrowserNeeded);
    let (resume_gate, _gate) = (stand.resume_gate.clone(), stand.sign_in_gate.clone());
    let dropped = Arc::clone(&stand.sign_ins_dropped);
    let (_runner, mut screen, _store) = start(root.path(), stand).await?;
    screen.commands.send(Command::OpenSources)?;
    resume_gate.ok_or("no gate")?.add_permits(1);
    wait_for(&mut screen, |state| {
        state
            .sources_form
            .as_ref()
            .is_some_and(|form| form.sign_in == SignInState::NeedsBrowser)
    })
    .await?;
    screen.commands.send(Command::ContinueSignIn)?;
    wait_for(&mut screen, |state| {
        state
            .sources_form
            .as_ref()
            .is_some_and(|form| form.sign_in == SignInState::WaitingForBrowser)
    })
    .await?;
    screen.commands.send(Command::CancelSignIn)?;
    wait_for(&mut screen, |state| state.sources_form.is_none()).await?;
    assert_eq!(dropped.load(Ordering::SeqCst), 1);
    Ok(())
}

#[tokio::test]
async fn starting_a_sync_saves_the_ticks_of_the_listed_sources_only() -> TestResult {
    let root = tempfile::tempdir()?;
    std::fs::create_dir_all(root.path().join("Me"))?;
    let source = |id: &str, kind, name: &str| Source {
        id: SourceId(id.to_owned()),
        kind,
        name: name.to_owned(),
        address: None,
    };
    let stand = Stand::new().list("mix", vec![Ok(page(&[("m1", "M")]))]);
    let (_runner, mut screen, store) = start(root.path(), stand).await?;
    store.set_ticks(
        &LibraryId::Own,
        &[
            source("liked-songs", SourceKind::Liked, "Liked Songs"),
            source("mix", SourceKind::SpotifyPlaylist, "Mix"),
        ],
    )?;
    let links = source("links", SourceKind::SingleLinks, "Links");
    let mut listing = store.begin_listing(&LibraryId::Own, &links)?;
    listing.add_page(&Page {
        entries: vec![link_song("https://soundcloud.com/a/1", "One")],
        unreadable: 0,
    })?;
    listing.finish(1)?;
    screen.commands.send(Command::StartSourcesSync {
        ticked: vec![SourceId("mix".to_owned())],
        import: None,
    })?;
    wait_for(&mut screen, |state| {
        state
            .sources
            .lines
            .iter()
            .any(|line| line.name == "Mix" && line.last_sync.is_some())
    })
    .await?;
    let ticks: Vec<(String, bool)> = store
        .sources(&LibraryId::Own)?
        .into_iter()
        .map(|info| (info.source.id.0, info.ticked))
        .collect();
    assert_eq!(
        ticks,
        [
            ("liked-songs".to_owned(), false),
            ("mix".to_owned(), true),
            ("links".to_owned(), true),
        ]
    );
    Ok(())
}

/// A library of two downloaded songs, with their files (`Band/Record/A.opus`, `B.opus`), in a
/// store in memory.
fn library_with_two_songs(root: &Path) -> Result<Store, Box<dyn std::error::Error>> {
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
    listing.add_page(&page(&[("s1", "A"), ("s2", "B")]))?;
    listing.finish(1)?;
    for claimed in store.claim(Stage::Download, 2)? {
        let path = root
            .join("Me/Band/Record")
            .join(format!("{}.opus", claimed.song.title));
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
    Ok(store)
}

#[tokio::test]
async fn opening_the_destinations_form_puts_the_playlists_in_it_and_the_players_follow_the_watched_list()
-> TestResult {
    let root = tempfile::tempdir()?;
    let store = library_with_two_songs(root.path())?;
    let (players_tx, players_rx) = watch::channel::<Arc<[Device]>>(Arc::from(vec![player()]));
    let (_runner, mut screen, _store) = start_world(
        root.path(),
        store,
        None,
        Stand::new(),
        jobs(),
        Tuning::default(),
        Some(players_rx),
    )
    .await?;
    wait_for(&mut screen, |state| state.players.len() == 1).await?;
    screen.commands.send(Command::OpenDestinations)?;
    let state = wait_for(&mut screen, |state| state.destinations_form.is_some()).await?;
    let form = state.destinations_form.ok_or("no form")?;
    assert_eq!(form.playlists.to_vec(), ["Liked Songs".to_owned()]);
    assert_eq!(form.plan, None);
    players_tx.send(Arc::from(Vec::new()))?;
    wait_for(&mut screen, |state| state.players.is_empty()).await?;
    screen.commands.send(Command::CloseDestinations)?;
    wait_for(&mut screen, |state| state.destinations_form.is_none()).await?;
    Ok(())
}

/// The answer a Destinations form gives for a folder with this choice.
fn answer(folder: &Path, choice: DestinationChoice) -> Command {
    Command::ShowDestination(DestinationAnswer {
        destination: Destination::folder(folder),
        choice,
    })
}

#[tokio::test]
async fn saying_what_is_on_show_works_out_the_plan_counting_what_is_already_there() -> TestResult {
    let root = tempfile::tempdir()?;
    let store = library_with_two_songs(root.path())?;
    let out = tempfile::tempdir()?;
    // A.opus is already at the folder, so only B.opus needs copying.
    std::fs::create_dir_all(out.path().join("Band/Record"))?;
    std::fs::write(out.path().join("Band/Record/A.opus"), b"audio")?;
    let (_runner, mut screen, _store) = start_with(root.path(), store, None, Stand::new()).await?;
    screen.commands.send(Command::OpenDestinations)?;
    wait_for(&mut screen, |state| state.destinations_form.is_some()).await?;
    let choice = DestinationChoice {
        keep_cover: false,
        ..DestinationChoice::default()
    };
    screen.commands.send(answer(out.path(), choice.clone()))?;
    let state = wait_for(&mut screen, |state| {
        state
            .destinations_form
            .as_ref()
            .is_some_and(|form| matches!(form.plan, Some(PlanStatus::Ready(_))))
    })
    .await?;
    let form = state.destinations_form.ok_or("no form")?;
    assert_eq!(
        form.plan,
        Some(PlanStatus::Ready(PlanSummary {
            files: 1,
            bytes: 5,
            estimated: false,
            already: 1,
            missing: 0,
            free_bytes: None,
            refusal: None,
        }))
    );
    Ok(())
}

#[tokio::test]
async fn start_begins_the_sync_out_one_per_destination_and_the_state_follows_it() -> TestResult {
    let root = tempfile::tempdir()?;
    let store = library_with_two_songs(root.path())?;
    let out = tempfile::tempdir()?;
    let (_runner, mut screen, _store) = start_with(root.path(), store, None, Stand::new()).await?;
    screen.commands.send(Command::OpenDestinations)?;
    // The form is made on a blocking thread; an answer sent before it is open has no form to go in.
    wait_for(&mut screen, |state| state.destinations_form.is_some()).await?;
    screen
        .commands
        .send(answer(out.path(), DestinationChoice::default()))?;
    wait_for(&mut screen, |state| {
        state
            .destinations_form
            .as_ref()
            .is_some_and(|form| matches!(form.plan, Some(PlanStatus::Ready(_))))
    })
    .await?;
    screen.commands.send(Command::StartSyncOut)?;
    // A second Start for the same plan finds nothing waiting, and changes nothing.
    screen.commands.send(Command::StartSyncOut)?;
    let state = wait_for(&mut screen, |state| {
        !state.destinations.sync_out_running
            && state
                .destinations
                .lines
                .first()
                .is_some_and(|line| line.songs_there == 2 && line.last_sync.is_some())
    })
    .await?;
    assert!(out.path().join("Band/Record/A.opus").is_file());
    assert!(out.path().join("Band/Record/B.opus").is_file());
    assert_eq!(state.destinations.finished.in_last_five_minutes(), 2);
    assert!(state.notices.is_empty(), "{:?}", state.notices);
    Ok(())
}

#[tokio::test]
async fn a_player_that_is_not_mounted_is_mounted_first_and_then_planned() -> TestResult {
    let root = tempfile::tempdir()?;
    let store = library_with_two_songs(root.path())?;
    let card = tempfile::tempdir()?;
    let unmounted = Device {
        mount_point: std::path::PathBuf::new(),
        not_mounted: Some("disk4s2".to_owned()),
        ..player()
    };
    let mut stand = Stand::new();
    stand.mount_at = Some(card.path().to_path_buf());
    let mounts = Arc::clone(&stand.mounts);
    let (_players_tx, players_rx) =
        watch::channel::<Arc<[Device]>>(Arc::from(vec![unmounted.clone()]));
    let (_runner, mut screen, _store) = start_world(
        root.path(),
        store,
        None,
        stand,
        jobs(),
        Tuning::default(),
        Some(players_rx),
    )
    .await?;
    screen.commands.send(Command::OpenDestinations)?;
    wait_for(&mut screen, |state| state.destinations_form.is_some()).await?;
    screen
        .commands
        .send(Command::ShowDestination(DestinationAnswer {
            destination: Destination::player(&unmounted),
            choice: DestinationChoice::default(),
        }))?;
    let state = wait_for(&mut screen, |state| {
        state
            .destinations_form
            .as_ref()
            .is_some_and(|form| matches!(form.plan, Some(PlanStatus::Ready(_))))
    })
    .await?;
    assert_eq!(mounts.load(Ordering::SeqCst), 1);
    assert_eq!(
        state.destinations_form.and_then(|form| form.plan),
        Some(PlanStatus::Ready(PlanSummary {
            files: 2,
            bytes: 10,
            estimated: false,
            already: 0,
            missing: 0,
            free_bytes: Some(1_000),
            refusal: None,
        }))
    );
    Ok(())
}

#[tokio::test]
async fn review_and_the_attention_list_open_and_close_in_the_state_and_applied_choices_reach_the_download_stage()
-> TestResult {
    let root = tempfile::tempdir()?;
    std::fs::create_dir_all(root.path().join("Me"))?;
    let store = Store::open_in_memory()?;
    store.set_session(Session::LibrariesFound(vec![LibraryId::Own]))?;
    let liked = Source {
        id: SourceId("liked-songs".to_owned()),
        kind: SourceKind::Liked,
        name: "Liked Songs".to_owned(),
        address: None,
    };
    let mut listing = store.begin_listing(&LibraryId::Own, &liked)?;
    listing.add_page(&page(&[("s1", "A"), ("s2", "B")]))?;
    listing.finish(1)?;
    let candidate = sdl_core::Candidate {
        video_id: "vid1".to_owned(),
        title: "A".to_owned(),
        artists: vec!["Band".to_owned()],
        album: Some("Record".to_owned()),
        duration: Some(Duration::from_secs(200)),
    };
    for claimed in store.claim(Stage::Download, 2)? {
        let outcome = if claimed.song.title == "A" {
            DownloadOutcome::Held {
                candidates: vec![candidate.clone()],
                reason: "No match".to_owned(),
            }
        } else {
            DownloadOutcome::Failed {
                reason: "yt-dlp failed".to_owned(),
            }
        };
        store.settle_download(&claimed.id, &outcome, 2)?;
    }
    let routes: Arc<Mutex<Vec<(String, Route)>>> = Arc::default();
    let recording = Jobs {
        download: {
            let routes = Arc::clone(&routes);
            Arc::new(move |claimed| {
                routes
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push((claimed.song.title.clone(), claimed.route));
                Box::pin(std::future::pending())
            })
        },
        ..jobs()
    };
    let (_runner, mut screen, _store) =
        start_full(root.path(), store, None, Stand::new(), recording).await?;
    screen.commands.send(Command::OpenReview(None))?;
    let state = wait_for(&mut screen, |state| state.songs_open.is_some()).await?;
    let Some(SongList::Review(held)) = state.songs_open else {
        return Err("Review was not opened".into());
    };
    assert_eq!(
        held.iter()
            .map(|song| song.song.title.as_str())
            .collect::<Vec<_>>(),
        ["A"]
    );
    let a = held[0].id.clone();
    screen.commands.send(Command::CloseReview)?;
    wait_for(&mut screen, |state| state.songs_open.is_none()).await?;
    screen.commands.send(Command::OpenAttention)?;
    let state = wait_for(&mut screen, |state| state.songs_open.is_some()).await?;
    let Some(SongList::Attention(list)) = state.songs_open else {
        return Err("the attention list was not opened".into());
    };
    let kinds: Vec<(AttentionKind, String)> = list
        .iter()
        .map(|item| (item.kind, item.title.clone()))
        .collect();
    assert_eq!(
        kinds,
        [
            (AttentionKind::Held, "A".to_owned()),
            (AttentionKind::Failed, "B".to_owned())
        ]
    );
    screen.commands.send(Command::CloseAttention)?;
    wait_for(&mut screen, |state| state.songs_open.is_none()).await?;
    screen.commands.send(Command::ApplyReview(vec![(
        a,
        ReviewChoice::Candidate(candidate.clone()),
    )]))?;
    wait_for(&mut screen, |state| {
        !state.sources.downloads_paused && state.sources.in_hand.len() == 1
    })
    .await?;
    assert_eq!(
        *routes.lock().unwrap_or_else(PoisonError::into_inner),
        [(
            "A".to_owned(),
            Route::Link {
                url: candidate.url()
            }
        )]
    );
    Ok(())
}

#[tokio::test]
async fn eject_clears_the_offer_unmounts_the_player_and_the_state_says_an_eject_runs() -> TestResult
{
    let root = tempfile::tempdir()?;
    let store = Store::open_in_memory()?;
    store.set_session(Session::Eject(Some(player())))?;
    let mut stand = Stand::new();
    let gate = Arc::new(Semaphore::new(0));
    stand.eject_gate = Some(Arc::clone(&gate));
    let ejected = Arc::clone(&stand.ejected);
    let (_runner, mut screen, _store) = start_with(root.path(), store, None, stand).await?;
    wait_for(&mut screen, |state| state.eject == Some(player())).await?;
    screen.commands.send(Command::Eject(player()))?;
    let state = wait_for(&mut screen, |state| state.eject.is_none() && state.ejecting).await?;
    assert!(
        ejected
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_empty()
    );
    assert_eq!(state.notices, Vec::new());
    gate.add_permits(1);
    wait_for(&mut screen, |state| !state.ejecting).await?;
    assert_eq!(
        *ejected.lock().unwrap_or_else(PoisonError::into_inner),
        ["SNOWSKY".to_owned()]
    );
    Ok(())
}

#[tokio::test]
async fn keeping_mounted_clears_the_offer_and_a_notice_is_dismissed_by_its_number() -> TestResult {
    let root = tempfile::tempdir()?;
    let store = Store::open_in_memory()?;
    store.set_session(Session::Eject(Some(player())))?;
    for message in ["first", "second"] {
        store.add_notice(&ErrorInfo {
            message: message.to_owned(),
            advice: "Try again.".to_owned(),
        })?;
    }
    let stand = Stand::new();
    let ejected = Arc::clone(&stand.ejected);
    let (_runner, mut screen, _store) = start_with(root.path(), store, None, stand).await?;
    let state = wait_for(&mut screen, |state| {
        state.eject.is_some() && state.notices.len() == 2
    })
    .await?;
    screen.commands.send(Command::KeepMounted)?;
    wait_for(&mut screen, |state| state.eject.is_none()).await?;
    let second = state.notices[1].id;
    screen.commands.send(Command::DismissNotice(second))?;
    let state = wait_for(&mut screen, |state| state.notices.len() == 1).await?;
    assert_eq!(state.notices[0].info.message, "first");
    assert!(
        ejected
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_empty()
    );
    Ok(())
}

#[tokio::test]
async fn missing_tools_are_recorded_at_start_and_an_install_runs_then_looks_again() -> TestResult {
    let root = tempfile::tempdir()?;
    let mut stand = Stand::new();
    stand.missing = vec![Tool::YtDlp];
    let gate = Arc::new(Semaphore::new(0));
    stand.install_gate = Some(Arc::clone(&gate));
    let (_runner, mut screen, _store) = start(root.path(), stand).await?;
    let state = wait_for(&mut screen, |state| !state.tools.missing.is_empty()).await?;
    assert_eq!(state.tools.missing, [Tool::YtDlp]);
    screen.commands.send(Command::InstallTools)?;
    let state = wait_for(&mut screen, |state| state.tools.installing).await?;
    assert_eq!(state.tools.missing, [Tool::YtDlp]);
    gate.add_permits(1);
    let state = wait_for(&mut screen, |state| !state.tools.installing).await?;
    assert_eq!(state.tools, sdl_core::ToolsStatus::default());
    Ok(())
}

#[tokio::test]
async fn an_install_that_fails_or_leaves_the_tool_off_the_path_says_how_it_ended() -> TestResult {
    let root = tempfile::tempdir()?;
    let mut stand = Stand::new();
    stand.missing = vec![Tool::Deno];
    stand.missing_after_install = vec![Tool::Deno];
    let (_runner, mut screen, _store) = start(root.path(), stand).await?;
    wait_for(&mut screen, |state| !state.tools.missing.is_empty()).await?;
    screen.commands.send(Command::InstallTools)?;
    let state = wait_for(&mut screen, |state| state.tools.install.is_some()).await?;
    assert_eq!(state.tools.install, Some(InstallOutcome::NotOnPathYet));
    assert!(!state.tools.installing);

    let mut failing = Stand::new();
    failing.missing = vec![Tool::Deno];
    failing.install_result = Err("mise could not reach the registry".to_owned());
    let (_runner, mut screen, _store) = start(root.path(), failing).await?;
    wait_for(&mut screen, |state| !state.tools.missing.is_empty()).await?;
    screen.commands.send(Command::InstallTools)?;
    let state = wait_for(&mut screen, |state| state.tools.install.is_some()).await?;
    assert_eq!(
        state.tools.install,
        Some(InstallOutcome::Failed(
            "mise could not reach the registry".to_owned()
        ))
    );
    Ok(())
}

#[tokio::test]
async fn no_check_is_made_while_a_stage_has_a_job_in_hand() -> TestResult {
    let root = tempfile::tempdir()?;
    std::fs::create_dir_all(root.path().join("Me"))?;
    let mut stand = Stand::new().list("liked-songs", vec![Ok(page(&[("s1", "A")]))]);
    stand.missing = vec![Tool::Ffmpeg];
    let calls = Arc::clone(&stand.missing_calls);
    let (_runner, mut screen, _store) = start(root.path(), stand).await?;
    wait_for(&mut screen, |state| !state.tools.missing.is_empty()).await?;
    screen.commands.send(Command::StartSourcesSync {
        ticked: vec![SourceId("liked-songs".to_owned())],
        import: None,
    })?;
    wait_for(&mut screen, |state| state.sources.in_hand.len() == 1).await?;
    screen.commands.send(Command::InstallTools)?;
    let state = wait_for(&mut screen, |state| state.tools.install.is_some()).await?;
    assert_eq!(state.tools.install, Some(InstallOutcome::NotOnPathYet));
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    Ok(())
}

/// Counts how many jobs were dropped before they answered.
struct Dropped(Arc<AtomicUsize>);

impl Drop for Dropped {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

/// Stand-in jobs whose download never answers and notes when it is dropped.
fn guarded_jobs(started: &Arc<AtomicUsize>, dropped: &Arc<AtomicUsize>) -> Jobs {
    let (started, dropped) = (Arc::clone(started), Arc::clone(dropped));
    Jobs {
        download: Arc::new(move |_claimed| {
            started.fetch_add(1, Ordering::SeqCst);
            let guard = Dropped(Arc::clone(&dropped));
            Box::pin(async move {
                let _guard = guard;
                std::future::pending().await
            })
        }),
        ..jobs()
    }
}

#[tokio::test]
async fn quit_aborts_the_downloads_in_hand_and_their_songs_stay_wanted() -> TestResult {
    let root = tempfile::tempdir()?;
    std::fs::create_dir_all(root.path().join("Me"))?;
    let (started, dropped) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let stand = Stand::new().list("liked-songs", vec![Ok(page(&[("s1", "A")]))]);
    let (runner, mut screen, _store) = start_full(
        root.path(),
        Store::open_in_memory()?,
        None,
        stand,
        guarded_jobs(&started, &dropped),
    )
    .await?;
    screen.commands.send(Command::StartSourcesSync {
        ticked: vec![SourceId("liked-songs".to_owned())],
        import: None,
    })?;
    wait_for(&mut screen, |state| state.sources.in_hand.len() == 1).await?;
    screen.commands.send(Command::Quit)?;
    tokio::time::timeout(Duration::from_secs(3), runner.finished()).await?;
    assert_eq!(dropped.load(Ordering::SeqCst), 1);
    let last = screen.state.borrow().clone();
    assert_eq!(last.sources.in_hand, Vec::<WantedSong>::new());
    assert_eq!(last.sources.counts.queued, 1);
    Ok(())
}

#[tokio::test]
async fn quit_waits_for_a_sync_outs_file_in_hand() -> TestResult {
    let root = tempfile::tempdir()?;
    let store = library_with_two_songs(root.path())?;
    let out = tempfile::tempdir()?;
    let (runner, mut screen, _store) = start_with(root.path(), store, None, Stand::new()).await?;
    screen.commands.send(Command::OpenDestinations)?;
    wait_for(&mut screen, |state| state.destinations_form.is_some()).await?;
    screen
        .commands
        .send(answer(out.path(), DestinationChoice::default()))?;
    wait_for(&mut screen, |state| {
        state
            .destinations_form
            .as_ref()
            .is_some_and(|form| matches!(form.plan, Some(PlanStatus::Ready(_))))
    })
    .await?;
    screen.commands.send(Command::StartSyncOut)?;
    screen.commands.send(Command::Quit)?;
    tokio::time::timeout(Duration::from_secs(3), runner.finished()).await?;
    let last = screen.state.borrow().clone();
    assert!(!last.destinations.sync_out_running);
    let line = last
        .destinations
        .lines
        .first()
        .ok_or("the destination has no line")?;
    assert!(line.songs_there >= 1, "{}", line.songs_there);
    let written = ["A", "B"]
        .iter()
        .filter(|title| {
            out.path()
                .join(format!("Band/Record/{title}.opus"))
                .is_file()
        })
        .count();
    assert_eq!(u64::try_from(written)?, line.songs_there);
    Ok(())
}

#[tokio::test]
async fn dropping_the_runner_aborts_every_stage_and_leaves_no_job_running() -> TestResult {
    let root = tempfile::tempdir()?;
    std::fs::create_dir_all(root.path().join("Me"))?;
    let (started, dropped) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let stand = Stand::new().list("liked-songs", vec![Ok(page(&[("s1", "A")]))]);
    let (runner, mut screen, _store) = start_full(
        root.path(),
        Store::open_in_memory()?,
        None,
        stand,
        guarded_jobs(&started, &dropped),
    )
    .await?;
    screen.commands.send(Command::StartSourcesSync {
        ticked: vec![SourceId("liked-songs".to_owned())],
        import: None,
    })?;
    wait_for(&mut screen, |state| state.sources.in_hand.len() == 1).await?;
    drop(runner);
    let gone = async {
        while dropped.load(Ordering::SeqCst) == 0 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(3), gone).await?;
    assert_eq!(started.load(Ordering::SeqCst), 1);
    Ok(())
}

#[tokio::test]
async fn asking_for_genres_again_makes_the_none_found_songs_wait_and_the_genre_stage_takes_them()
-> TestResult {
    let root = tempfile::tempdir()?;
    std::fs::create_dir_all(root.path().join("Me"))?;
    let store = library_with_two_songs(root.path())?;
    for claimed in store.claim(Stage::Genre, 10)? {
        store.settle_genre(&claimed.id, GenreOutcome::NoneFound, 3)?;
    }
    let (_runner, mut screen, _store) = start_with(root.path(), store, None, Stand::new()).await?;
    let state = wait_for(&mut screen, |state| state.library.genres.none_found == 2).await?;
    assert_eq!(state.library.genres.has, 0);
    screen.commands.send(Command::AskGenresAgain)?;
    wait_for(&mut screen, |state| state.library.genres.has == 2).await?;
    Ok(())
}

#[tokio::test]
async fn showing_destinations_and_cancelling_the_form_leaves_the_destination_lines_as_they_were()
-> TestResult {
    let root = tempfile::tempdir()?;
    let store = library_with_two_songs(root.path())?;
    let (_runner, mut screen, _store) = start_with(root.path(), store, None, Stand::new()).await?;
    screen.commands.send(Command::OpenDestinations)?;
    let before = wait_for(&mut screen, |state| state.destinations_form.is_some())
        .await?
        .destinations;
    for _ in 0..3 {
        let out = tempfile::tempdir()?;
        screen
            .commands
            .send(answer(out.path(), DestinationChoice::default()))?;
        wait_for(&mut screen, |state| {
            state
                .destinations_form
                .as_ref()
                .is_some_and(|form| matches!(form.plan, Some(PlanStatus::Ready(_))))
        })
        .await?;
        screen.commands.send(Command::CloseDestinations)?;
        wait_for(&mut screen, |state| state.destinations_form.is_none()).await?;
        screen.commands.send(Command::OpenDestinations)?;
        wait_for(&mut screen, |state| state.destinations_form.is_some()).await?;
    }
    screen.commands.send(Command::CloseDestinations)?;
    let after = wait_for(&mut screen, |state| state.destinations_form.is_none())
        .await?
        .destinations;
    assert_eq!(after.lines, before.lines);
    Ok(())
}

#[tokio::test]
async fn a_chosen_song_whose_library_file_is_gone_is_counted_in_the_plan_and_start_is_possible()
-> TestResult {
    let root = tempfile::tempdir()?;
    let store = library_with_two_songs(root.path())?;
    let out = tempfile::tempdir()?;
    let (_runner, mut screen, _store) = start_with(root.path(), store, None, Stand::new()).await?;
    // The genre stage starts only when the start-up reconcile has ended, and it finds both songs;
    // the file goes after that.
    wait_for(&mut screen, |state| state.library.genres.has == 2).await?;
    screen.commands.send(Command::OpenDestinations)?;
    wait_for(&mut screen, |state| state.destinations_form.is_some()).await?;
    std::fs::remove_file(root.path().join("Me/Band/Record/B.opus"))?;
    screen
        .commands
        .send(answer(out.path(), DestinationChoice::default()))?;
    let state = wait_for(&mut screen, |state| {
        state
            .destinations_form
            .as_ref()
            .is_some_and(|form| matches!(form.plan, Some(PlanStatus::Ready(_))))
    })
    .await?;
    let Some(PlanStatus::Ready(summary)) = state.destinations_form.and_then(|form| form.plan)
    else {
        return Err("no ready plan".into());
    };
    assert_eq!((summary.files, summary.missing), (1, 1));
    assert!(summary.can_start());
    Ok(())
}

#[tokio::test]
async fn no_stage_works_on_a_library_that_was_not_found_while_another_is_chosen_and_downloading()
-> TestResult {
    let root = tempfile::tempdir()?;
    std::fs::create_dir_all(root.path().join("Me"))?;
    let store = Store::open_in_memory()?;
    store.save_library(&LibraryId::Own, "Me")?;
    let ana = LibraryId::Other("Ana".to_owned());
    store.save_library(&ana, "Ana")?;
    store.set_session(Session::LibrariesFound(vec![ana.clone()]))?;
    let liked = Source {
        id: SourceId("liked-songs".to_owned()),
        kind: SourceKind::Liked,
        name: "Liked Songs".to_owned(),
        address: None,
    };
    let mut listing = store.begin_listing(&ana, &liked)?;
    listing.add_page(&page(&[("a1", "Waiting"), ("a2", "Wanted")]))?;
    listing.finish(1)?;
    // Ana's first song is downloaded and waits for its genre; the second stays wanted.
    for claimed in store.claim(Stage::Download, 1)? {
        store.settle_download(
            &claimed.id,
            &DownloadOutcome::Landed {
                path: root.path().join("Ana/Band/Record/Waiting.opus"),
                format: sdl_core::Format::Opus,
                has_cover: false,
            },
            2,
        )?;
    }
    let titles: Arc<Mutex<Vec<String>>> = Arc::default();
    let genres = Arc::new(AtomicUsize::new(0));
    let recording = Jobs {
        download: {
            let titles = Arc::clone(&titles);
            Arc::new(move |claimed| {
                titles
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push(claimed.song.title.clone());
                Box::pin(std::future::pending())
            })
        },
        enrich: {
            let genres = Arc::clone(&genres);
            Arc::new(move |_claimed, _file| {
                genres.fetch_add(1, Ordering::SeqCst);
                Box::pin(async { GenreOutcome::Found })
            })
        },
    };
    let stand = Stand::new().link(
        "https://soundcloud.com/a/1",
        LinkKind::Song,
        vec![Page {
            entries: vec![link_song("https://soundcloud.com/a/1", "One")],
            unreadable: 0,
        }],
    );
    let (_runner, mut screen, _store) =
        start_full(root.path(), store, None, stand, recording).await?;
    wait_for(&mut screen, |state| state.notices.len() == 1).await?;
    screen.commands.send(Command::AddLinks(vec![
        "https://soundcloud.com/a/1".to_owned(),
    ]))?;
    screen.commands.send(Command::ResumeDownloads)?;
    let waited = async {
        loop {
            if !titles
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .is_empty()
            {
                return;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(3), waited)
        .await
        .map_err(|_| "no download started for the chosen library")?;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(
        *titles.lock().unwrap_or_else(PoisonError::into_inner),
        ["One".to_owned()]
    );
    assert_eq!(genres.load(Ordering::SeqCst), 0);
    assert!(!root.path().join("Ana").exists());
    Ok(())
}

#[tokio::test]
async fn lists_that_cannot_be_fetched_close_the_sources_form_with_a_notice() -> TestResult {
    let root = tempfile::tempdir()?;
    let failed = ErrorInfo {
        message: "Spotify could not be reached".to_owned(),
        advice: "Check the connection, then open Sources again.".to_owned(),
    };
    let mut stand = Stand::new();
    stand.lists_fail = Some(failed.clone());
    let (_runner, mut screen, _store) = start(root.path(), stand).await?;
    screen.commands.send(Command::OpenSources)?;
    let state = wait_for(&mut screen, |state| !state.notices.is_empty()).await?;
    assert_eq!(
        state
            .notices
            .iter()
            .map(|notice| notice.info.clone())
            .collect::<Vec<_>>(),
        [failed]
    );
    wait_for(&mut screen, |state| state.sources_form.is_none()).await?;
    Ok(())
}

#[tokio::test]
async fn a_keychain_problem_becomes_one_notice_and_the_form_still_opens() -> TestResult {
    let root = tempfile::tempdir()?;
    let stand = Stand::new().choices(vec![choice("liked-songs", "Liked Songs", 5)]);
    *stand
        .keychain
        .lock()
        .unwrap_or_else(PoisonError::into_inner) = Some("cannot save".to_owned());
    let (_runner, mut screen, _store) = start(root.path(), stand).await?;
    screen.commands.send(Command::OpenSources)?;
    let state = wait_for(&mut screen, |state| {
        !state.notices.is_empty()
            && state
                .sources_form
                .as_ref()
                .is_some_and(|form| !form.lists.is_empty())
    })
    .await?;
    assert_eq!(
        state
            .notices
            .iter()
            .map(|notice| notice.info.message.clone())
            .collect::<Vec<_>>(),
        [format!(
            "{} could not keep your sign-in: cannot save",
            sdl_spotify::SECRET_STORE
        )]
    );
    Ok(())
}

#[tokio::test]
async fn a_rate_limit_ends_the_sync_before_the_import_from_a_player() -> TestResult {
    let root = tempfile::tempdir()?;
    std::fs::create_dir_all(root.path().join("Me"))?;
    let limited = ErrorInfo::from(sdl_spotify::SpotifyError::RateLimited {
        retry_after: Some(Duration::from_secs(300)),
    });
    let stand = Stand::new()
        .list("liked-songs", vec![Err(limited)])
        .import(vec![Page {
            entries: vec![player_file(
                "U-1:Music/A/one.opus",
                "One",
                "/Volumes/SNOWSKY/Music/A/one.opus",
            )],
            unreadable: 0,
        }]);
    let calls = Arc::clone(&stand.import_calls);
    let (_runner, mut screen, store) = start(root.path(), stand).await?;
    store.set_ticks(
        &LibraryId::Own,
        &[Source {
            id: SourceId("liked-songs".to_owned()),
            kind: SourceKind::Liked,
            name: "Liked Songs".to_owned(),
            address: None,
        }],
    )?;
    screen.commands.send(Command::StartSourcesSync {
        ticked: vec![SourceId("liked-songs".to_owned())],
        import: Some(ImportChoice {
            player: player(),
            folders: vec!["Music".to_owned()],
        }),
    })?;
    wait_for(&mut screen, |state| !state.notices.is_empty()).await?;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(
        calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_empty()
    );
    Ok(())
}

#[tokio::test]
async fn the_eject_offer_ends_when_its_player_goes() -> TestResult {
    let root = tempfile::tempdir()?;
    let store = Store::open_in_memory()?;
    let device = player();
    let (players_tx, players_rx) = watch::channel::<Arc<[Device]>>(Arc::from(vec![device.clone()]));
    let (_runner, mut screen, store) = start_world(
        root.path(),
        store,
        None,
        Stand::new(),
        jobs(),
        Tuning::default(),
        Some(players_rx),
    )
    .await?;
    wait_for(&mut screen, |state| state.players.len() == 1).await?;
    store.set_session(Session::Eject(Some(device.clone())))?;
    // A change of the list that keeps the player keeps the offer.
    players_tx.send(Arc::from(vec![device.clone(), device]))?;
    let state = wait_for(&mut screen, |state| state.players.len() == 2).await?;
    assert!(state.eject.is_some());
    players_tx.send(Arc::from(Vec::new()))?;
    wait_for(&mut screen, |state| {
        state.players.is_empty() && state.eject.is_none()
    })
    .await?;
    Ok(())
}

/// A library folder with two files the store does not know, so the reconcile reads their tags.
fn unknown_files(root: &Path) -> TestResult {
    for name in ["x", "y"] {
        let path = root.join(format!("Me/Band/Record/{name}.opus"));
        std::fs::create_dir_all(path.parent().ok_or("no folder")?)?;
        std::fs::write(path, b"audio")?;
    }
    Ok(())
}

/// What the store says of the chosen library: songs wanted and songs in all.
fn counts_in(store: &Store) -> Result<(u64, u64), Box<dyn std::error::Error>> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_secs();
    let state = store.state(&store.chosen_library()?, now)?;
    Ok((state.sources.counts.queued, state.library.total()))
}

#[tokio::test]
async fn a_command_is_answered_while_the_reconcile_runs() -> TestResult {
    let root = tempfile::tempdir()?;
    unknown_files(root.path())?;
    let hold = Arc::new(TagHold::default());
    let _release = Release(Arc::clone(&hold));
    let stand = Stand::new().holding_reconcile(&hold);
    let (_runner, mut screen, _store) = start(root.path(), stand).await?;
    hold.reached().await?;
    screen.commands.send(Command::OpenDestinations)?;
    wait_for(&mut screen, |state| state.destinations_form.is_some()).await?;
    assert_eq!(hold.left.load(Ordering::SeqCst), 0);
    Ok(())
}

#[tokio::test]
async fn downloads_asked_for_during_the_reconcile_start_when_it_ends() -> TestResult {
    let root = tempfile::tempdir()?;
    unknown_files(root.path())?;
    let hold = Arc::new(TagHold::default());
    let _release = Release(Arc::clone(&hold));
    let downloads = Arc::new(AtomicUsize::new(0));
    let stand = Stand::new()
        .list("liked-songs", vec![Ok(page(&[("s1", "A")]))])
        .holding_reconcile(&hold);
    let (_runner, mut screen, _store) = start_full(
        root.path(),
        Store::open_in_memory()?,
        None,
        stand,
        counting_jobs(&downloads),
    )
    .await?;
    hold.reached().await?;
    screen.commands.send(Command::StartSourcesSync {
        ticked: vec![SourceId("liked-songs".to_owned())],
        import: None,
    })?;
    let state = wait_for(&mut screen, |state| {
        state.sources.counts.queued == 1
            && state
                .sources
                .lines
                .iter()
                .all(|line| !line.being_listed && line.last_sync.is_some())
    })
    .await?;
    assert!(state.sources.downloads_paused);
    assert_eq!(state.sources.in_hand, Vec::<WantedSong>::new());
    assert_eq!(downloads.load(Ordering::SeqCst), 0);
    hold.open();
    let state = wait_for(&mut screen, |state| {
        !state.sources.downloads_paused && state.sources.in_hand.len() == 1
    })
    .await?;
    assert_eq!(state.sources.in_hand[0].title, "A");
    assert_eq!(downloads.load(Ordering::SeqCst), 1);
    Ok(())
}

/// Seeds the two-song library, removes one song's file, and holds the reconcile at the other.
async fn held_over_a_changed_library() -> Result<
    (
        tempfile::TempDir,
        Release,
        (Runner, ScreenHandle, Store),
        (u64, u64),
    ),
    Box<dyn std::error::Error>,
> {
    let root = tempfile::tempdir()?;
    let store = library_with_two_songs(root.path())?;
    std::fs::remove_file(root.path().join("Me/Band/Record/B.opus"))?;
    let before = counts_in(&store)?;
    let hold = Arc::new(TagHold::default());
    let release = Release(Arc::clone(&hold));
    let stand = Stand::new().holding_reconcile(&hold);
    let started = start_with(root.path(), store, None, stand).await?;
    hold.reached().await?;
    Ok((root, release, started, before))
}

/// After the held read is let go, waits long enough for a reconcile that was not stopped to have
/// written, and says what the store holds. The state offers nothing to wait on for a write that
/// must not happen.
async fn after_release(
    hold: &TagHold,
    store: &Store,
) -> Result<(u64, u64), Box<dyn std::error::Error>> {
    hold.open();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(hold.left.load(Ordering::SeqCst), 1);
    counts_in(store)
}

#[tokio::test]
async fn quit_during_the_reconcile_does_not_wait_for_it_and_nothing_partial_is_written()
-> TestResult {
    let (_root, release, (runner, screen, store), before) = held_over_a_changed_library().await?;
    screen.commands.send(Command::Quit)?;
    tokio::time::timeout(Duration::from_secs(3), runner.finished()).await?;
    assert_eq!(after_release(&release.0, &store).await?, before);
    Ok(())
}

#[tokio::test]
async fn dropping_the_runner_during_the_reconcile_stops_it_and_nothing_partial_is_written()
-> TestResult {
    let (_root, release, (runner, _screen, store), before) = held_over_a_changed_library().await?;
    drop(runner);
    assert_eq!(after_release(&release.0, &store).await?, before);
    Ok(())
}

#[tokio::test]
async fn a_plan_for_a_known_destination_records_what_it_found_there() -> TestResult {
    let root = tempfile::tempdir()?;
    let store = library_with_two_songs(root.path())?;
    let out = tempfile::tempdir()?;
    // The folder is known from an earlier sync, and A.opus was put there by other means.
    store.remember_destination(
        &Destination::folder(out.path()),
        &DestinationChoice::default(),
        None,
        None,
    )?;
    std::fs::create_dir_all(out.path().join("Band/Record"))?;
    std::fs::write(out.path().join("Band/Record/A.opus"), b"audio")?;
    let (_runner, mut screen, _store) = start_with(root.path(), store, None, Stand::new()).await?;
    wait_for(&mut screen, |state| state.library.genres.has == 2).await?;
    screen.commands.send(Command::OpenDestinations)?;
    wait_for(&mut screen, |state| state.destinations_form.is_some()).await?;
    screen
        .commands
        .send(answer(out.path(), DestinationChoice::default()))?;
    let state = wait_for(&mut screen, |state| {
        state
            .destinations
            .lines
            .first()
            .is_some_and(|line| line.songs_there == 1)
    })
    .await?;
    let line = state.destinations.lines.first().ok_or("no line")?;
    assert_eq!((line.songs_there, line.to_copy()), (1, 1));
    Ok(())
}

#[tokio::test]
async fn a_listing_shows_how_far_it_has_got_of_the_songs_the_form_said_the_list_has() -> TestResult
{
    let root = tempfile::tempdir()?;
    std::fs::create_dir_all(root.path().join("Me"))?;
    let stand = Stand::new()
        .choices(vec![choice("liked-songs", "Liked Songs", 5)])
        .list(
            "liked-songs",
            vec![
                Ok(page(&[("s1", "A"), ("s2", "B")])),
                Ok(page(&[("s3", "C")])),
            ],
        )
        .gated("liked-songs");
    let gate = Arc::clone(&stand.gate);
    let (_runner, mut screen, _store) = start(root.path(), stand).await?;
    screen.commands.send(Command::OpenSources)?;
    wait_for(&mut screen, |state| {
        state
            .sources_form
            .as_ref()
            .is_some_and(|form| !form.lists.is_empty())
    })
    .await?;
    screen.commands.send(Command::StartSourcesSync {
        ticked: vec![SourceId("liked-songs".to_owned())],
        import: None,
    })?;
    wait_for(&mut screen, |state| {
        state.sources.lines.iter().any(|line| {
            line.listed
                == Some(sdl_core::Listed {
                    entries: 2,
                    of: Some(5),
                })
        })
    })
    .await?;
    gate.add_permits(1);
    wait_for(&mut screen, |state| {
        state
            .sources
            .lines
            .iter()
            .all(|line| line.listed.is_none() && line.last_sync.is_some())
    })
    .await?;
    Ok(())
}

#[tokio::test]
async fn reading_the_library_at_start_is_in_the_state_until_it_ends() -> TestResult {
    let root = tempfile::tempdir()?;
    unknown_files(root.path())?;
    let hold = Arc::new(TagHold::default());
    let _release = Release(Arc::clone(&hold));
    let stand = Stand::new().holding_reconcile(&hold);
    let (_runner, mut screen, _store) = start(root.path(), stand).await?;
    hold.reached().await?;
    wait_for(&mut screen, |state| state.library.reading).await?;
    hold.open();
    wait_for(&mut screen, |state| !state.library.reading).await?;
    Ok(())
}

#[tokio::test]
async fn a_rate_limit_and_entries_left_out_are_notices_of_their_kind() -> TestResult {
    let root = tempfile::tempdir()?;
    std::fs::create_dir_all(root.path().join("Me"))?;
    let limited = ErrorInfo::from(sdl_spotify::SpotifyError::RateLimited { retry_after: None });
    let unreadable = Page {
        unreadable: 2,
        ..page(&[("s1", "A")])
    };
    let stand = Stand::new().list("liked-songs", vec![Ok(unreadable), Err(limited)]);
    let (_runner, mut screen, _store) = start(root.path(), stand).await?;
    screen.commands.send(Command::StartSourcesSync {
        ticked: vec![SourceId("liked-songs".to_owned())],
        import: None,
    })?;
    let state = wait_for(&mut screen, |state| state.notices.len() == 2).await?;
    let kinds: Vec<sdl_core::NoticeKind> = state.notices.iter().map(|notice| notice.kind).collect();
    assert_eq!(
        kinds,
        vec![
            sdl_core::NoticeKind::RateLimit,
            sdl_core::NoticeKind::Skipped
        ]
    );
    Ok(())
}

#[tokio::test]
async fn a_sources_sync_tries_the_held_songs_again() -> TestResult {
    let root = tempfile::tempdir()?;
    std::fs::create_dir_all(root.path().join("Me"))?;
    let store = Store::open_in_memory()?;
    store.set_session(Session::LibrariesFound(vec![LibraryId::Own]))?;
    let liked = Source {
        id: SourceId("liked-songs".to_owned()),
        kind: SourceKind::Liked,
        name: "Liked Songs".to_owned(),
        address: None,
    };
    let mut listing = store.begin_listing(&LibraryId::Own, &liked)?;
    listing.add_page(&page(&[("s1", "A"), ("s2", "B")]))?;
    listing.finish(1)?;
    for claimed in store.claim(Stage::Download, 2)? {
        store.settle_download(
            &claimed.id,
            &DownloadOutcome::Held {
                candidates: Vec::new(),
                reason: "No match".to_owned(),
            },
            2,
        )?;
    }
    let stand = Stand::new().list("liked-songs", vec![Ok(page(&[("s1", "A"), ("s2", "B")]))]);
    let (_runner, mut screen, _store) = start_with(root.path(), store, None, stand).await?;
    wait_for(&mut screen, |state| state.sources.counts.held == 2).await?;
    screen.commands.send(Command::StartSourcesSync {
        ticked: vec![SourceId("liked-songs".to_owned())],
        import: None,
    })?;
    wait_for(&mut screen, |state| {
        state.sources.counts.held == 0 && state.sources.counts.queued == 2
    })
    .await?;
    Ok(())
}
