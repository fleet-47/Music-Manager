//! What a pasted link contains (F5), as pages of wanted songs.
//!
//! The one call, [`pages`], runs `yt-dlp` ([`sdl_core::process`]) and reads its JSON with `serde`;
//! the reading itself is pure and tested without the binary.

use std::collections::HashSet;
use std::ffi::OsString;
use std::time::Duration;

use futures::stream::{self, StreamExt};
use sdl_core::{
    Entry, ErrorInfo, Page, Pages, Route, SongSource, Source, SourceId, SourceKind, WantedSong,
};
use serde::Deserialize;
use url::Url;

use crate::YoutubeError;

/// What a link is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkKind {
    /// A playlist link: it becomes a saved, ticked source (F5). Its ID is the playlist's own ID,
    /// its name the playlist's title (the ID when the title is empty), and its address the one
    /// it was read from, so it can be listed again.
    Playlist(Source),
    /// A single video: its song joins the library's one `Links` source (F5).
    Song,
}

/// What a link is and the songs it lists.
pub struct Linked {
    /// What the link is.
    pub kind: LinkKind,
    /// The link's items in order, one page per item.
    pub pages: Pages,
}

/// One item of a flat listing. A flat listing can lack fields, so only the URL is relied on;
/// the item's own metadata is read separately.
#[derive(Debug, Clone, PartialEq, Eq)]
struct LinkItem {
    /// The item's own URL, as the listing gave it. Empty for an entry the site reports as
    /// unavailable (private or removed): the listing gives it no address.
    url: String,
    /// Video id (may be empty).
    id: String,
}

/// What the flat listing says a link is.
struct LinkListing {
    kind: LinkKind,
    items: Vec<LinkItem>,
}

/// The fields of `yt-dlp`'s JSON that either call reads. Missing and `null` both read as `None`.
#[derive(Debug, Default, Deserialize)]
struct Json {
    #[serde(rename = "_type")]
    kind: Option<String>,
    id: Option<String>,
    url: Option<String>,
    title: Option<String>,
    track: Option<String>,
    artist: Option<String>,
    uploader: Option<String>,
    album: Option<String>,
    duration: Option<f64>,
    thumbnail: Option<String>,
    thumbnails: Option<Vec<Thumbnail>>,
    webpage_url: Option<String>,
    original_url: Option<String>,
    entries: Option<Vec<Option<Json>>>,
}

/// One entry of `yt-dlp`'s `thumbnails` list (worst first).
#[derive(Debug, Default, Deserialize)]
struct Thumbnail {
    url: Option<String>,
}

/// The cover: `thumbnail` when it is a JPEG or PNG, else the best JPEG or PNG in `thumbnails`
/// (`yt-dlp` lists them worst first), else `thumbnail`. `YouTube`'s best thumbnail is usually
/// WebP, which `lofty` cannot store as a cover (`Picture::from_reader` knows PNG, JPEG, GIF, BMP
/// and TIFF only), so taking it would fail the song's tag write; the same picture is also served
/// as JPEG.
fn cover(thumbnail: Option<String>, thumbnails: Option<Vec<Thumbnail>>) -> Option<String> {
    let storable = |url: &str| {
        Url::parse(url).is_ok_and(|parsed| {
            let path = parsed.path().to_ascii_lowercase();
            [".jpg", ".jpeg", ".png"]
                .iter()
                .any(|ext| path.ends_with(ext))
        })
    };
    let thumbnail = text(thumbnail);
    if thumbnail.as_deref().is_some_and(storable) {
        return thumbnail;
    }
    thumbnails
        .unwrap_or_default()
        .into_iter()
        .rev()
        .filter_map(|entry| text(entry.url))
        .find(|url| storable(url))
        .or(thumbnail)
}

/// The text when it has anything in it.
fn text(value: Option<String>) -> Option<String> {
    value.filter(|text| !text.trim().is_empty())
}

fn args(flags: &[&str], url: &str) -> Vec<OsString> {
    flags
        .iter()
        .copied()
        .chain(["--", url])
        .map(OsString::from)
        .collect()
}

/// What a link is and its pages (F5): `yt-dlp --dump-single-json --flat-playlist -- <url>` for
/// the items and, for a playlist, its name; then each item that is not in `delivered` is read with
/// `yt-dlp --dump-single-json --no-playlist -- <item url>` when its page is asked for, so a song
/// can start downloading as soon as it is read.
///
/// # Errors
/// A notice naming the link when `yt-dlp` cannot list it.
pub async fn pages(
    url: &str,
    delivered: impl IntoIterator<Item = String>,
) -> Result<Linked, ErrorInfo> {
    pages_with(crate::ytdlp, url, delivered.into_iter().collect()).await
}

/// [`pages`] over any way of running `yt-dlp`.
async fn pages_with<F, Fut>(
    run: F,
    url: &str,
    delivered: HashSet<String>,
) -> Result<Linked, ErrorInfo>
where
    F: Fn(Vec<OsString>) -> Fut + Clone + Send + Sync + 'static,
    Fut: Future<Output = Result<Vec<u8>, YoutubeError>> + Send,
{
    let listing = run(args(&["--dump-single-json", "--flat-playlist"], url))
        .await
        .and_then(|out| parse_listing(&out, url))
        .map_err(|error| notice(url, &error))?;
    Ok(Linked {
        kind: listing.kind,
        pages: stream::unfold(
            (listing.items.into_iter(), run, delivered),
            |(mut items, run, delivered)| async move {
                let item = items.next()?;
                let page = if item.url.is_empty() {
                    Page {
                        entries: Vec::new(),
                        unreadable: 1,
                    }
                } else if delivered.contains(&key_of(&item)) {
                    Page {
                        entries: vec![Entry::Delivered(key_of(&item))],
                        unreadable: 0,
                    }
                } else {
                    read_page(&run, &item).await
                };
                Some((Ok(page), (items, run, delivered)))
            },
        )
        .boxed(),
    })
}

/// The key of a listed item (F8), by the same rule as the song it will become.
fn key_of(item: &LinkItem) -> String {
    WantedSong {
        source: SongSource::Link {
            item_url: item.url.clone(),
            video_id: item.id.clone(),
        },
        title: String::new(),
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
    .key()
    .to_owned()
}

/// The page of one item: its own metadata, read with
/// `yt-dlp --dump-single-json --no-playlist -- <item url>`. An item that cannot be read is left
/// out and counted (F5), so the items after it go on.
async fn read_page<F, Fut>(run: &F, item: &LinkItem) -> Page
where
    F: Fn(Vec<OsString>) -> Fut,
    Fut: Future<Output = Result<Vec<u8>, YoutubeError>>,
{
    match run(args(&["--dump-single-json", "--no-playlist"], &item.url))
        .await
        .and_then(|out| parse_item(&out, item))
    {
        Ok(song) => Page {
            entries: vec![Entry::Wanted {
                route: route_of(item, &song),
                song: Box::new(song),
            }],
            unreadable: 0,
        },
        Err(_) => Page {
            entries: Vec::new(),
            unreadable: 1,
        },
    }
}

/// How an item's audio is got (F3): an item on `music.youtube.com` is its own source and is
/// fetched as given; every other item, plain `YouTube` included, is matched. The one place the
/// rule lives.
fn route_of(item: &LinkItem, song: &WantedSong) -> Route {
    match &song.source {
        SongSource::Link { item_url, .. } if is_music_link(&item.url) => Route::Link {
            url: item_url.clone(),
        },
        _ => Route::Search,
    }
}

/// The notice for a link or an item of it that could not be read.
fn notice(url: &str, error: &YoutubeError) -> ErrorInfo {
    ErrorInfo {
        message: format!("{url} could not be read: {error}"),
        advice: match error {
            YoutubeError::YtDlpNotFound => "Install yt-dlp and try again.".to_owned(),
            _ => "Check the link and try again.".to_owned(),
        },
    }
}

fn parse_json(bytes: &[u8]) -> Result<Json, YoutubeError> {
    serde_json::from_slice(bytes).map_err(|error| YoutubeError::Listing(error.to_string()))
}

fn parse_listing(bytes: &[u8], address: &str) -> Result<LinkListing, YoutubeError> {
    let json = parse_json(bytes)?;
    if json.kind.as_deref() != Some("playlist") {
        // A single video: its own URL as typed (so a `music.youtube.com` link stays one).
        let url = text(json.original_url)
            .or_else(|| text(json.webpage_url))
            .or_else(|| text(json.url))
            .ok_or_else(|| YoutubeError::Listing("the link has no address".to_owned()))?;
        return Ok(LinkListing {
            kind: LinkKind::Song,
            items: vec![LinkItem {
                url,
                id: json.id.unwrap_or_default(),
            }],
        });
    }
    let id = json.id.unwrap_or_default();
    let name = text(json.title).unwrap_or_else(|| id.clone());
    let items = json
        .entries
        .unwrap_or_default()
        .into_iter()
        .map(|entry| {
            let entry = entry.unwrap_or_default();
            LinkItem {
                url: text(entry.url)
                    .or_else(|| text(entry.webpage_url))
                    .unwrap_or_default(),
                id: entry.id.unwrap_or_default(),
            }
        })
        .collect();
    Ok(LinkListing {
        kind: LinkKind::Playlist(Source {
            id: SourceId(id),
            kind: SourceKind::LinkPlaylist,
            name,
            address: Some(address.to_owned()),
        }),
        items,
    })
}

fn parse_item(bytes: &[u8], item: &LinkItem) -> Result<WantedSong, YoutubeError> {
    let json = parse_json(bytes)?;
    let title = text(json.track)
        .or_else(|| text(json.title))
        .ok_or_else(|| YoutubeError::Listing("the item has no title".to_owned()))?;
    let artist = text(json.artist).or_else(|| text(json.uploader));
    let video_id = text(json.id).unwrap_or_else(|| item.id.clone());
    Ok(WantedSong {
        source: SongSource::Link {
            item_url: text(json.webpage_url).unwrap_or_else(|| item.url.clone()),
            video_id,
        },
        title,
        artists: artist.into_iter().collect(),
        album: text(json.album),
        album_artist: None,
        track_number: None,
        disc_number: None,
        date: None,
        isrc: None,
        duration: json
            .duration
            .map(f64::round)
            .and_then(|secs| Duration::try_from_secs_f64(secs).ok()),
        cover_url: cover(json.thumbnail, json.thumbnails),
    })
}

/// Whether `url` is a `music.youtube.com` link: such an item is its own source and downloads
/// without matching. Every other link, plain `YouTube` included, is matched (F3).
fn is_music_link(url: &str) -> bool {
    Url::parse(url)
        .ok()
        .and_then(|parsed| parsed.host_str().map(|host| host == "music.youtube.com"))
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    use super::*;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    fn item(url: &str) -> LinkItem {
        LinkItem {
            url: url.to_owned(),
            id: "listed".to_owned(),
        }
    }

    #[test]
    fn only_music_youtube_is_its_own_source() {
        assert!(is_music_link("https://music.youtube.com/watch?v=abc"));
        assert!(!is_music_link("https://www.youtube.com/watch?v=abc"));
        assert!(!is_music_link("https://youtu.be/abc"));
        assert!(!is_music_link("https://evil.example/music.youtube.com"));
        assert!(!is_music_link("not a url"));
    }

    /// A stand-in for `yt-dlp`: answers each command by the address it ends with, from recorded
    /// output, and remembers the commands it was given.
    #[derive(Clone, Default)]
    struct Recorded {
        answers: Arc<HashMap<String, String>>,
        commands: Arc<Mutex<Vec<Vec<String>>>>,
    }

    impl Recorded {
        fn new(answers: &[(&str, &str)]) -> Self {
            Self {
                answers: Arc::new(
                    answers
                        .iter()
                        .map(|(url, json)| ((*url).to_owned(), (*json).to_owned()))
                        .collect(),
                ),
                commands: Arc::default(),
            }
        }

        fn run(
            &self,
            args: &[OsString],
        ) -> impl Future<Output = Result<Vec<u8>, YoutubeError>> + Send + use<> {
            let words: Vec<String> = args
                .iter()
                .map(|arg| arg.to_string_lossy().into_owned())
                .collect();
            let answer = words
                .last()
                .and_then(|url| self.answers.get(url))
                .cloned()
                .ok_or_else(|| YoutubeError::YtDlp("no recorded answer".to_owned()));
            if let Ok(mut commands) = self.commands.lock() {
                commands.push(words);
            }
            async move { answer.map(String::into_bytes) }
        }

        fn commands(&self) -> Vec<Vec<String>> {
            self.commands.lock().map(|c| c.clone()).unwrap_or_default()
        }
    }

    async fn pages_of(linked: Linked) -> Result<Vec<Page>, String> {
        let all: Vec<Result<Page, ErrorInfo>> = linked.pages.collect().await;
        all.into_iter()
            .map(|page| page.map_err(|error| error.message))
            .collect()
    }

    fn link_song(title: &str, artist: &str, id: &str, url: &str) -> WantedSong {
        WantedSong {
            source: SongSource::Link {
                item_url: url.to_owned(),
                video_id: id.to_owned(),
            },
            title: title.to_owned(),
            artists: vec![artist.to_owned()],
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

    /// The page of one `music.youtube.com` song: fetched as given (F3).
    fn one(song: WantedSong) -> Page {
        let url = match &song.source {
            SongSource::Link { item_url, .. } => item_url.clone(),
            _ => String::new(),
        };
        Page {
            entries: vec![Entry::Wanted {
                song: Box::new(song),
                route: Route::Link { url },
            }],
            unreadable: 0,
        }
    }

    const PLAYLIST: &str = r#"{"_type":"playlist","id":"PL1","title":"Road trip","entries":[
        {"url":"https://music.youtube.com/watch?v=b","title":"B","id":"b"},
        {"url":"https://music.youtube.com/watch?v=a","title":"A","id":"a"}]}"#;
    const ITEM_B: &str = r#"{"id":"b","title":"B","uploader":"Chan","webpage_url":"https://music.youtube.com/watch?v=b"}"#;
    const ITEM_A: &str = r#"{"id":"a","title":"A","uploader":"Chan","webpage_url":"https://music.youtube.com/watch?v=a"}"#;

    #[tokio::test]
    async fn a_playlist_link_gives_its_name_and_one_page_per_item_in_order() -> TestResult {
        let tool = Recorded::new(&[
            ("https://music.youtube.com/playlist?list=PL1", PLAYLIST),
            ("https://music.youtube.com/watch?v=b", ITEM_B),
            ("https://music.youtube.com/watch?v=a", ITEM_A),
        ]);
        let run = tool.clone();
        let linked = pages_with(
            move |args| run.run(&args),
            "https://music.youtube.com/playlist?list=PL1",
            HashSet::new(),
        )
        .await
        .map_err(|error| error.message)?;
        let pages = pages_of(linked).await?;
        assert_eq!(
            pages,
            [
                one(link_song(
                    "B",
                    "Chan",
                    "b",
                    "https://music.youtube.com/watch?v=b"
                )),
                one(link_song(
                    "A",
                    "Chan",
                    "a",
                    "https://music.youtube.com/watch?v=a"
                )),
            ]
        );
        assert_eq!(
            tool.commands().first().map(Vec::as_slice),
            Some(
                [
                    "--dump-single-json",
                    "--flat-playlist",
                    "--",
                    "https://music.youtube.com/playlist?list=PL1"
                ]
                .map(String::from)
                .as_slice()
            )
        );
        Ok(())
    }

    #[tokio::test]
    async fn an_item_already_delivered_is_listed_by_its_key_alone_and_not_read() -> TestResult {
        let url = "https://music.youtube.com/playlist?list=PL1";
        let tool = Recorded::new(&[
            (url, PLAYLIST),
            ("https://music.youtube.com/watch?v=b", ITEM_B),
            ("https://music.youtube.com/watch?v=a", ITEM_A),
        ]);
        let run = tool.clone();
        let delivered = HashSet::from(["b".to_owned()]);
        let linked = pages_with(move |args| run.run(&args), url, delivered)
            .await
            .map_err(|error| error.message)?;
        let pages = pages_of(linked).await?;
        assert_eq!(
            pages,
            [
                Page {
                    entries: vec![Entry::Delivered("b".to_owned())],
                    unreadable: 0,
                },
                one(link_song(
                    "A",
                    "Chan",
                    "a",
                    "https://music.youtube.com/watch?v=a"
                )),
            ]
        );
        let read: Vec<String> = tool
            .commands()
            .iter()
            .filter_map(|command| command.last().cloned())
            .collect();
        assert_eq!(
            read,
            [url, "https://music.youtube.com/watch?v=a"],
            "the delivered item's own metadata is never asked for"
        );
        Ok(())
    }

    #[tokio::test]
    async fn an_entry_reported_unavailable_is_left_out_and_counted_as_unreadable() -> TestResult {
        let url = "https://music.youtube.com/playlist?list=PL1";
        let listing = r#"{"_type":"playlist","id":"PL1","title":"Mix","entries":[
            {"url":null,"title":"[Private video]","id":"p"},
            null,
            {"url":"https://music.youtube.com/watch?v=a","title":"A","id":"a"}]}"#;
        let tool = Recorded::new(&[
            (url, listing),
            ("https://music.youtube.com/watch?v=a", ITEM_A),
        ]);
        let run = tool.clone();
        let linked = pages_with(move |args| run.run(&args), url, HashSet::new())
            .await
            .map_err(|error| error.message)?;
        let unreadable = Page {
            entries: Vec::new(),
            unreadable: 1,
        };
        assert_eq!(
            pages_of(linked).await?,
            [
                unreadable.clone(),
                unreadable,
                one(link_song(
                    "A",
                    "Chan",
                    "a",
                    "https://music.youtube.com/watch?v=a"
                )),
            ]
        );
        Ok(())
    }

    #[tokio::test]
    async fn an_item_whose_own_metadata_cannot_be_read_is_counted_and_the_rest_go_on() -> TestResult
    {
        let url = "https://music.youtube.com/playlist?list=PL1";
        let listing = r#"{"_type":"playlist","id":"PL1","title":"Mix","entries":[
            {"url":"https://music.youtube.com/watch?v=x","title":"X","id":"x"},
            {"url":"https://music.youtube.com/watch?v=a","title":"A","id":"a"}]}"#;
        let tool = Recorded::new(&[
            (url, listing),
            ("https://music.youtube.com/watch?v=a", ITEM_A),
        ]);
        let run = tool.clone();
        let linked = pages_with(move |args| run.run(&args), url, HashSet::new())
            .await
            .map_err(|error| error.message)?;
        assert_eq!(
            pages_of(linked).await?,
            [
                Page {
                    entries: Vec::new(),
                    unreadable: 1,
                },
                one(link_song(
                    "A",
                    "Chan",
                    "a",
                    "https://music.youtube.com/watch?v=a"
                )),
            ]
        );
        Ok(())
    }

    #[tokio::test]
    async fn an_items_own_metadata_becomes_a_wanted_song_as_f5_maps_it() -> TestResult {
        let url = "https://www.youtube.com/watch?v=v";
        let playlist = r#"{"_type":"playlist","id":"PL","title":"L","entries":[
            {"url":"https://www.youtube.com/watch?v=v","id":"v"},
            {"url":"https://www.youtube.com/watch?v=w","id":"w"}]}"#;
        let first = r#"{"id":"v","track":"Song","title":"Song (Official Video)","artist":"Band",
            "uploader":"BandVEVO","album":"Album","duration":213.4,
            "thumbnail":"https://i.ytimg.com/vi_webp/v/maxresdefault.webp",
            "thumbnails":[{"url":"https://i.ytimg.com/vi/v/hqdefault.jpg"},
                {"url":"https://i.ytimg.com/vi/v/maxresdefault.jpg"},
                {"url":"https://i.ytimg.com/vi_webp/v/maxresdefault.webp"}],
            "webpage_url":"https://www.youtube.com/watch?v=v"}"#;
        let second = r#"{"id":"w","title":"Some Video","track":"","artist":null,"uploader":"Channel",
            "thumbnail":"https://i/w.webp","webpage_url":"https://www.youtube.com/watch?v=w"}"#;
        // Recorded answers by address: the listing, then each item.
        let answers = Recorded {
            answers: Arc::new(HashMap::from([
                (
                    "https://www.youtube.com/playlist?list=PL".to_owned(),
                    playlist.to_owned(),
                ),
                (url.to_owned(), first.to_owned()),
                (
                    "https://www.youtube.com/watch?v=w".to_owned(),
                    second.to_owned(),
                ),
            ])),
            commands: Arc::default(),
        };
        let linked = pages_with(
            move |args| answers.run(&args),
            "https://www.youtube.com/playlist?list=PL",
            HashSet::new(),
        )
        .await
        .map_err(|error| error.message)?;
        let pages = pages_of(linked).await?;
        let wanted = |song: WantedSong| Entry::Wanted {
            song: Box::new(song),
            route: Route::Search,
        };
        let expected_first = WantedSong {
            album: Some("Album".to_owned()),
            duration: Some(Duration::from_secs(213)),
            cover_url: Some("https://i.ytimg.com/vi/v/maxresdefault.jpg".to_owned()),
            ..link_song("Song", "Band", "v", url)
        };
        let expected_second = WantedSong {
            cover_url: Some("https://i/w.webp".to_owned()),
            ..link_song(
                "Some Video",
                "Channel",
                "w",
                "https://www.youtube.com/watch?v=w",
            )
        };
        assert_eq!(
            pages,
            [
                Page {
                    entries: vec![wanted(expected_first)],
                    unreadable: 0
                },
                Page {
                    entries: vec![wanted(expected_second)],
                    unreadable: 0
                },
            ]
        );
        Ok(())
    }

    #[tokio::test]
    async fn a_music_youtube_item_carries_its_own_address_and_every_other_item_is_searched()
    -> TestResult {
        let url = "https://www.youtube.com/playlist?list=PL";
        let listing = r#"{"_type":"playlist","id":"PL","title":"Mix","entries":[
            {"url":"https://music.youtube.com/watch?v=m","id":"m"},
            {"url":"https://www.youtube.com/watch?v=y","id":"y"}]}"#;
        let music = r#"{"id":"m","title":"M","webpage_url":"https://music.youtube.com/watch?v=m"}"#;
        let plain = r#"{"id":"y","title":"Y","webpage_url":"https://www.youtube.com/watch?v=y"}"#;
        let tool = Recorded::new(&[
            (url, listing),
            ("https://music.youtube.com/watch?v=m", music),
            ("https://www.youtube.com/watch?v=y", plain),
        ]);
        let linked = pages_with(move |args| tool.run(&args), url, HashSet::new())
            .await
            .map_err(|error| error.message)?;
        let routes: Vec<Route> = pages_of(linked)
            .await?
            .into_iter()
            .flat_map(|page| page.entries)
            .filter_map(|entry| match entry {
                Entry::Wanted { route, .. } => Some(route),
                Entry::Delivered(_) => None,
            })
            .collect();
        assert_eq!(
            routes,
            [
                Route::Link {
                    url: "https://music.youtube.com/watch?v=m".to_owned()
                },
                Route::Search,
            ]
        );
        Ok(())
    }

    #[tokio::test]
    async fn a_playlist_link_answers_with_a_source_that_keeps_the_address_it_was_read_from()
    -> TestResult {
        let address = "https://www.youtube.com/playlist?list=PL1&si=x";
        let tool = Recorded::new(&[(address, PLAYLIST)]);
        let linked = pages_with(move |args| tool.run(&args), address, HashSet::new())
            .await
            .map_err(|error| error.message)?;
        assert_eq!(
            linked.kind,
            LinkKind::Playlist(Source {
                id: SourceId("PL1".to_owned()),
                kind: SourceKind::LinkPlaylist,
                name: "Road trip".to_owned(),
                address: Some(address.to_owned()),
            })
        );
        Ok(())
    }

    #[tokio::test]
    async fn a_single_link_gives_one_song() -> TestResult {
        let url = "https://music.youtube.com/watch?v=b";
        let video = r#"{"_type":"video","id":"b","title":"B","webpage_url":"https://music.youtube.com/watch?v=b","original_url":"https://music.youtube.com/watch?v=b"}"#;
        let tool = Recorded::new(&[(url, video)]);
        let linked = pages_with(move |args| tool.run(&args), url, HashSet::new())
            .await
            .map_err(|error| error.message)?;
        assert_eq!(linked.kind, LinkKind::Song);
        let pages = pages_of(linked).await?;
        assert_eq!(pages.len(), 1);
        assert_eq!(pages.first().map(|page| page.entries.len()), Some(1));
        Ok(())
    }

    #[test]
    fn unreadable_json_is_a_listing_error() {
        assert!(matches!(
            parse_listing(b"not json", "https://x/y"),
            Err(YoutubeError::Listing(_))
        ));
    }

    #[test]
    fn an_item_prefers_track_and_artist_over_title_and_uploader() -> TestResult {
        let json = br#"{"id":"v","track":"Song","title":"Song (Official Video)","artist":"Band",
            "uploader":"BandVEVO","album":"Album","duration":213.4,"thumbnail":"https://i/t.jpg",
            "webpage_url":"https://www.youtube.com/watch?v=v"}"#;
        let song = parse_item(json, &item("https://music.youtube.com/watch?v=v"))?;
        assert_eq!(song.title, "Song");
        assert_eq!(song.artists, ["Band"]);
        assert_eq!(song.album.as_deref(), Some("Album"));
        assert_eq!(song.duration, Some(Duration::from_secs(213)));
        assert_eq!(song.cover_url.as_deref(), Some("https://i/t.jpg"));
        assert_eq!(
            song.source,
            SongSource::Link {
                item_url: "https://www.youtube.com/watch?v=v".into(),
                video_id: "v".into(),
            }
        );
        Ok(())
    }

    #[test]
    fn an_item_falls_back_to_title_and_uploader_and_is_matched_off_music() -> TestResult {
        let json = br#"{"title":"Some Video","track":"","artist":null,"uploader":"Channel"}"#;
        let song = parse_item(json, &item("https://www.youtube.com/watch?v=x"))?;
        assert_eq!(song.title, "Some Video");
        assert_eq!(song.artists, ["Channel"]);
        assert_eq!(song.album, None);
        assert_eq!(song.duration, None);
        assert_eq!(
            song.source,
            SongSource::Link {
                item_url: "https://www.youtube.com/watch?v=x".into(),
                video_id: "listed".into(),
            }
        );
        Ok(())
    }

    #[test]
    fn a_webp_thumbnail_is_swapped_for_the_best_jpeg_of_the_same_picture() -> TestResult {
        // The shape of real `yt-dlp` output for a `YouTube` Music track (2026.10.26).
        let json = br#"{"title":"T","uploader":"U",
            "thumbnail":"https://i.ytimg.com/vi_webp/v/maxresdefault.webp",
            "thumbnails":[{"url":"https://i.ytimg.com/vi/v/hqdefault.jpg?sqp=x"},
                {"url":"https://i.ytimg.com/vi_webp/v/hqdefault.webp"},
                {"url":"https://i.ytimg.com/vi/v/maxresdefault.jpg"},
                {"url":"https://i.ytimg.com/vi_webp/v/maxresdefault.webp"}]}"#;
        let song = parse_item(json, &item("https://music.youtube.com/watch?v=v"))?;
        assert_eq!(
            song.cover_url.as_deref(),
            Some("https://i.ytimg.com/vi/v/maxresdefault.jpg")
        );
        let only_webp = br#"{"title":"T","thumbnail":"https://i/x.webp","thumbnails":[]}"#;
        let song = parse_item(only_webp, &item("https://x/y"))?;
        assert_eq!(song.cover_url.as_deref(), Some("https://i/x.webp"));
        Ok(())
    }

    #[test]
    fn an_item_with_no_title_is_an_error() {
        let result = parse_item(br#"{"title":"","artist":"A"}"#, &item("https://x/y"));
        assert!(matches!(result, Err(YoutubeError::Listing(_))));
    }

    #[test]
    fn the_url_is_always_after_the_separator() {
        let args = args(&["--dump-single-json"], "--bad");
        assert_eq!(args.last().and_then(|a| a.to_str()), Some("--bad"));
        assert_eq!(args.get(1).and_then(|a| a.to_str()), Some("--"));
    }
}
