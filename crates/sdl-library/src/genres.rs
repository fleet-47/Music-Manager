//! Genres (F6): the genre stage's one job, [`enrich`]. It hides the `MusicBrainz` client, its pace
//! and its release cache.

use std::collections::HashMap;
use std::io::{Cursor, Seek as _};
use std::net::SocketAddr;
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use lofty::file::TaggedFileExt as _;
use lofty::probe::Probe;
use lofty::tag::{Accessor as _, Tag};
use musicbrainz_rs::api_bindium::ApiClient;
use musicbrainz_rs::api_bindium::ureq::config::Config;
use musicbrainz_rs::api_bindium::ureq::http::Uri;
use musicbrainz_rs::api_bindium::ureq::unversioned::resolver::{
    DefaultResolver, ResolvedSocketAddrs, Resolver,
};
use musicbrainz_rs::api_bindium::ureq::unversioned::transport::{DefaultConnector, NextTimeout};
use musicbrainz_rs::api_bindium::ureq::{self, Agent};
use musicbrainz_rs::client::MusicBrainzClient;
use musicbrainz_rs::entity::genre::Genre;
use musicbrainz_rs::entity::recording::{Recording, RecordingSearchQuery};
use musicbrainz_rs::entity::release::Release;
use musicbrainz_rs::prelude::*;
use sdl_core::landing::write_atomic;
use sdl_core::{GenreOutcome, SongId, WantedSong};
use tokio::sync::OnceCell;

use crate::LibraryError;
use crate::tags::save_with_id;

/// Extra tag data from `MusicBrainz`. A missing value stays `None` and leaves its tag empty.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Enrichment {
    /// Genre.
    pub genre: Option<String>,
    /// Total tracks on the song's disc.
    pub track_total: Option<u32>,
    /// Number of discs on the release.
    pub disc_total: Option<u32>,
}

/// What one release lookup yields: the disc total and the release group's top genre.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct ReleaseInfo {
    disc_total: Option<u32>,
    group_genre: Option<String>,
}

/// Release lookups by release ID, cached for one run: one lookup per release ID, even when
/// several songs of the same album are looked up at once.
#[derive(Debug, Default)]
struct ReleaseCache {
    releases: Mutex<HashMap<String, Arc<OnceCell<ReleaseInfo>>>>,
}

impl ReleaseCache {
    /// The cell for `release_id`; the first caller to initialise it makes the one lookup.
    fn cell(&self, release_id: &str) -> Arc<OnceCell<ReleaseInfo>> {
        let mut map = self.releases.lock().unwrap_or_else(PoisonError::into_inner);
        Arc::clone(map.entry(release_id.to_owned()).or_default())
    }
}

/// Look up genre and totals by ISRC. Uses one process-wide `MusicBrainzClient` with a generic
/// User-Agent ([`USER_AGENT`]), so its `rate_limit` limiter is shared by every concurrent song.
///
/// `MusicBrainz` calls per song with an ISRC: one recording search (`isrc:<code>`), one recording
/// lookup (`inc=genres+artists+releases+media`; the response carries the genres of the recording
/// and of its artists), and one release lookup per release ID per run (`inc=genres+release-groups+media`,
/// through `cache`), which gives the disc total and the release group's genres. `musicbrainz_rs`
/// 0.14 has no `release-groups` include on a recording lookup, so the release group's genre comes
/// from that release lookup instead.
///
/// Genre: the recording's top genre, else its release group's, else its first artist's. Track
/// total: the track count of the medium whose position is the song's disc number, on the release
/// whose title matches the album. Missing data stays `None`.
///
/// # Errors
/// The recording search or lookup failed; the pipeline treats this as empty data. A failed
/// release lookup is not an error: the recording's genre and the track total are still returned.
async fn lookup(song: &WantedSong, cache: &ReleaseCache) -> Result<Enrichment, LibraryError> {
    let Some(isrc) = song.isrc.as_deref() else {
        return Ok(Enrichment::default());
    };
    let client = mb_client();
    let query = RecordingSearchQuery::query_builder().isrc(isrc).build();
    let found = Recording::search(query)
        .execute_with_client_async(client)
        .await
        .map_err(|e| LibraryError::MusicBrainz(e.to_string()))?;
    let Some(first) = found.entities.first() else {
        return Ok(Enrichment::default());
    };
    let recording = Recording::fetch()
        .id(&first.id)
        .with_genres()
        .with_artists()
        .with_releases()
        .with_medias()
        .execute_with_client_async(client)
        .await
        .map_err(|e| LibraryError::MusicBrainz(e.to_string()))?;
    let matched = matching_release(&recording, song);
    let release = match matched {
        Some((release, _)) => {
            let cell = cache.cell(&release.id);
            // A failed release lookup loses only what comes from the release (disc total and
            // the release group's genre); the recording's own genre and the track total stay.
            cell.get_or_try_init(|| release_info(&release.id))
                .await
                .ok()
                .cloned()
        }
        None => None,
    };
    let artist_genres = recording
        .artist_credit
        .iter()
        .flatten()
        .next()
        .and_then(|credit| credit.artist.genres.as_deref());
    let genre = top_genre(recording.genres.as_deref())
        .or_else(|| release.as_ref().and_then(|r| r.group_genre.clone()))
        .or_else(|| top_genre(artist_genres));
    Ok(Enrichment {
        genre,
        track_total: matched.map(|(_, total)| total),
        disc_total: release.and_then(|r| r.disc_total),
    })
}

/// The one release lookup for a release ID: medium count and the release group's top genre.
async fn release_info(release_id: &str) -> Result<ReleaseInfo, LibraryError> {
    let release = Release::fetch()
        .id(release_id)
        .with_genres()
        .with_release_groups()
        .with_media()
        .execute_with_client_async(mb_client())
        .await
        .map_err(|e| LibraryError::MusicBrainz(e.to_string()))?;
    Ok(ReleaseInfo {
        disc_total: release
            .media
            .as_ref()
            .and_then(|media| u32::try_from(media.len()).ok()),
        group_genre: release
            .release_group
            .as_ref()
            .and_then(|group| top_genre(group.genres.as_deref())),
    })
}

/// The genre with the highest vote count; the first of equals.
fn top_genre(genres: Option<&[Genre]>) -> Option<String> {
    let mut best: Option<&Genre> = None;
    for genre in genres.unwrap_or_default() {
        if best.is_none_or(|b| genre.count.unwrap_or(0) > b.count.unwrap_or(0)) {
            best = Some(genre);
        }
    }
    best.map(|genre| genre.name.clone())
}

/// The first release whose title matches the album and that has a medium at the song's disc
/// number, with that medium's track count.
fn matching_release<'a>(recording: &'a Recording, song: &WantedSong) -> Option<(&'a Release, u32)> {
    let album = song.album.as_deref()?;
    let disc = song.disc_number.unwrap_or(1);
    recording
        .releases
        .iter()
        .flatten()
        .filter(|release| release.title.eq_ignore_ascii_case(album))
        .find_map(|release| {
            let medium = release
                .media
                .iter()
                .flatten()
                .find(|medium| medium.position == Some(disc))?;
            Some((release, medium.track_count))
        })
}

/// What every `MusicBrainz` request says it comes from: the app, its version and where its
/// maintainer can be reached, as `MusicBrainz` requires (F6).
const USER_AGENT: &str = concat!(
    "sdl/",
    env!("CARGO_PKG_VERSION"),
    " ( https://github.com/fleet-47/Music-Manager )"
);

/// The one process-wide client: the rate limiter lives inside it. Its agent tries a host's IPv4
/// addresses before its IPv6 ones ([`Ipv4First`]).
fn mb_client() -> &'static MusicBrainzClient {
    static CLIENT: OnceLock<MusicBrainzClient> = OnceLock::new();
    CLIENT.get_or_init(|| {
        let config = Config::builder().user_agent(USER_AGENT).build();
        let agent = Agent::with_parts(config, DefaultConnector::default(), Ipv4First::default());
        MusicBrainzClient::builder()
            .api_client(ApiClient::builder().agent(agent).build())
            .build()
    })
}

/// ureq's own resolver with the IPv4 addresses moved to the front (F6). ureq connects to the
/// addresses in order and has no connect timeout by default, so an IPv6 address that does not
/// answer costs the system's 75 seconds before IPv4 is tried; IPv6 is still used when no IPv4
/// address is there or none connects.
#[derive(Debug, Default)]
struct Ipv4First(DefaultResolver);

impl Resolver for Ipv4First {
    fn resolve(
        &self,
        uri: &Uri,
        config: &Config,
        timeout: NextTimeout,
    ) -> Result<ResolvedSocketAddrs, ureq::Error> {
        let mut addrs = self.0.resolve(uri, config, timeout)?;
        ipv4_first(&mut addrs);
        Ok(addrs)
    }
}

/// IPv4 addresses first, each family in the order it came (the sort is stable).
fn ipv4_first(addrs: &mut [SocketAddr]) {
    addrs.sort_by_key(SocketAddr::is_ipv6);
}

/// Write what a lookup found into the song's `file`, with the song's ID (F6).
///
/// # Errors
/// The file cannot be read, tagged or written.
pub fn apply(file: &Path, id: &SongId, found: &Enrichment) -> Result<(), LibraryError> {
    let tag_err = |message: String| LibraryError::Tag {
        path: file.to_path_buf(),
        message,
    };
    let mut bytes = Cursor::new(std::fs::read(file).map_err(|e| tag_err(e.to_string()))?);
    let mut tagged = Probe::new(&mut bytes)
        .guess_file_type()
        .map_err(|e| tag_err(e.to_string()))?
        .read()
        .map_err(|e| tag_err(e.to_string()))?;
    let file_type = tagged.file_type();
    let tag_type = tagged.primary_tag_type();
    if tagged.primary_tag().is_none() {
        tagged.insert_tag(Tag::new(tag_type));
    }
    let mut tag = tagged
        .primary_tag()
        .ok_or_else(|| tag_err("no writable tag".to_owned()))?
        .clone();
    if let Some(genre) = &found.genre {
        tag.set_genre(genre.clone());
    }
    if let Some(n) = found.track_total {
        tag.set_track_total(n);
    }
    if let Some(n) = found.disc_total {
        tag.set_disk_total(n);
    }
    bytes.rewind().map_err(|e| tag_err(e.to_string()))?;
    save_with_id(tag, file_type, id, &mut bytes).map_err(tag_err)?;
    write_atomic(file, bytes.get_ref()).map_err(|e| tag_err(e.to_string()))
}

/// Add genre, track total, disc total and the song's ID to the song's `file` (F6). One
/// `MusicBrainz` client and one cache of release lookups serve the whole process.
///
/// *File gone*: the file is not there. *None*: `MusicBrainz` had no genre, or the song has no ISRC
/// to ask with (nothing is requested then). *Try later*: the request failed.
pub async fn enrich(file: &Path, id: &SongId, song: &WantedSong) -> GenreOutcome {
    if !file.exists() {
        return GenreOutcome::FileGone;
    }
    let Ok(found) = lookup(song, release_cache()).await else {
        return GenreOutcome::TryLater;
    };
    if apply(file, id, &found).is_err() {
        return GenreOutcome::TryLater;
    }
    if found.genre.is_some() {
        GenreOutcome::Found
    } else {
        GenreOutcome::NoneFound
    }
}

/// The cache of release lookups, kept for the app's life.
fn release_cache() -> &'static ReleaseCache {
    static CACHE: OnceLock<ReleaseCache> = OnceLock::new();
    CACHE.get_or_init(ReleaseCache::default)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tags::{Cover, read, tag};
    use crate::testkit::{TestResult, make_audio, make_cover, make_song, serve_once};
    use lofty::file::TaggedFileExt;
    use lofty::picture::PictureType;
    use lofty::tag::{Accessor, ItemKey};
    use sdl_core::SongSource;

    #[test]
    fn ipv4_addresses_are_tried_before_ipv6_ones() -> Result<(), std::net::AddrParseError> {
        let mut addrs: Vec<SocketAddr> = vec![
            "[2a01:4f8:c011:f68::1]:443".parse()?,
            "142.132.241.153:443".parse()?,
            "[2a01:4f8:c011:f68::2]:443".parse()?,
            "142.132.241.154:443".parse()?,
        ];
        ipv4_first(&mut addrs);
        let shown: Vec<String> = addrs.iter().map(ToString::to_string).collect();
        assert_eq!(
            shown,
            [
                "142.132.241.153:443",
                "142.132.241.154:443",
                "[2a01:4f8:c011:f68::1]:443",
                "[2a01:4f8:c011:f68::2]:443",
            ]
        );
        // IPv6 alone is kept: it is the fallback when a host has no IPv4 address.
        let mut only_v6: Vec<SocketAddr> = vec!["[2a01:4f8:c011:f68::1]:443".parse()?];
        ipv4_first(&mut only_v6);
        assert_eq!(only_v6.len(), 1);
        Ok(())
    }

    fn genre(name: &str, count: Option<u32>) -> Genre {
        Genre {
            id: None,
            count,
            name: name.to_owned(),
            disambiguation: None,
        }
    }

    #[test]
    fn top_genre_is_highest_count_first_of_equals() {
        let genres = [
            genre("a", Some(1)),
            genre("b", Some(5)),
            genre("c", Some(5)),
            genre("d", None),
        ];
        assert_eq!(top_genre(Some(&genres)), Some("b".to_owned()));
        assert_eq!(top_genre(Some(&[])), None);
        assert_eq!(top_genre(None), None);
    }

    #[test]
    fn release_cache_hands_out_one_cell_per_release_id() {
        let cache = ReleaseCache::default();
        assert!(Arc::ptr_eq(&cache.cell("r"), &cache.cell("r")));
        assert!(!Arc::ptr_eq(&cache.cell("r"), &cache.cell("q")));
    }

    fn song(isrc: Option<&str>) -> WantedSong {
        WantedSong {
            source: SongSource::Spotify {
                track_id: "trk".into(),
            },
            title: "Blue in Green".into(),
            artists: vec!["Miles Davis".into()],
            album: Some("Kind of Blue".into()),
            album_artist: Some("Miles Davis".into()),
            track_number: Some(3),
            disc_number: Some(1),
            date: None,
            isrc: isrc.map(str::to_owned),
            duration: None,
            cover_url: None,
        }
    }

    #[tokio::test]
    async fn enrich_says_file_gone_for_a_missing_file_and_none_for_a_song_without_an_isrc()
    -> TestResult {
        let dir = tempfile::tempdir()?;
        let id = SongId("id-1".into());
        let gone = dir.path().join("gone.opus");
        assert_eq!(
            enrich(&gone, &id, &song(Some("USSM15900001"))).await,
            GenreOutcome::FileGone
        );
        assert!(!gone.exists(), "no file is made");
        let file = dir.path().join("t.opus");
        make_audio(&file, 1)?;
        assert_eq!(
            enrich(&file, &id, &song(None)).await,
            GenreOutcome::NoneFound
        );
        assert_eq!(read(&file)?.song_id, Some(id), "the song's ID is written");
        Ok(())
    }

    /// The pictures of a file as (type, size).
    fn pictures(file: &Path) -> Result<Vec<(PictureType, usize)>, Box<dyn std::error::Error>> {
        let tagged = lofty::read_from_path(file)?;
        let tag = tagged.primary_tag().ok_or("no tag")?;
        Ok(tag
            .pictures()
            .iter()
            .map(|picture| (picture.pic_type(), picture.data().len()))
            .collect())
    }

    /// The names in `dir`, sorted.
    fn names(dir: &Path) -> Result<Vec<String>, std::io::Error> {
        let mut found = Vec::new();
        for entry in std::fs::read_dir(dir)? {
            found.push(entry?.file_name().to_string_lossy().into_owned());
        }
        found.sort();
        Ok(found)
    }

    #[tokio::test]
    async fn what_a_lookup_found_is_written_whole_with_the_song_id_and_nothing_else_changes()
    -> TestResult {
        let id = SongId("0b9e6c1e-5d0a-4c53-9a53-3a1f2e7d4c10".into());
        let found = Enrichment {
            genre: Some("Jazz".into()),
            track_total: Some(5),
            disc_total: Some(1),
        };
        for ext in ["opus", "m4a", "mp3"] {
            let dir = tempfile::tempdir()?;
            let file = dir.path().join(format!("t.{ext}"));
            make_audio(&file, 1)?;
            let mut wanted = song(Some("USSM15900001"));
            wanted.artists = vec!["Miles Davis".into(), "Bill Evans".into()];
            wanted.cover_url = Some(serve_once(make_cover(&dir.path().join("c.png"))?)?);
            assert_eq!(tag(&file, &wanted, &id).await?, Cover::Stored, "{ext}");
            let before = read(&file)?;
            assert!(!before.has_genre, "{ext}");
            let cover_before = pictures(&file)?;
            let stream_before = crate::testkit::probe(&file)?;

            apply(&file, &id, &found)?;

            let after = read(&file)?;
            assert!(after.has_genre, "{ext}");
            assert_eq!(
                (&after.song_id, &after.title, &after.artists, &after.album),
                (
                    &before.song_id,
                    &before.title,
                    &before.artists,
                    &before.album
                ),
                "{ext}: the other tags are unchanged"
            );
            assert_eq!(after.song_id, Some(id.clone()), "{ext}");
            let tagged = lofty::read_from_path(&file)?;
            let tag = tagged.primary_tag().ok_or("no tag")?;
            assert_eq!(tag.genre().as_deref(), Some("Jazz"), "{ext}");
            assert_eq!(
                (tag.track(), tag.track_total()),
                (Some(3), Some(5)),
                "{ext}"
            );
            assert_eq!((tag.disk(), tag.disk_total()), (Some(1), Some(1)), "{ext}");
            assert_eq!(tag.get_string(ItemKey::Isrc), Some("USSM15900001"), "{ext}");
            assert_eq!(
                pictures(&file)?,
                cover_before,
                "{ext}: the cover is untouched"
            );
            assert_eq!(cover_before.len(), 1, "{ext}");
            let stream_after = crate::testkit::probe(&file)?;
            for key in ["codec_name", "sample_rate", "channels"] {
                assert_eq!(
                    stream_before.get(key),
                    stream_after.get(key),
                    "{ext}: {key}"
                );
            }
            assert_eq!(
                names(dir.path())?,
                ["c.png".to_owned(), format!("t.{ext}")],
                "{ext}: no temp file is left"
            );

            // A file `sdl` did not tag gains the song's ID too.
            let other = dir.path().join(format!("other.{ext}"));
            make_song(&other, 1, "Else")?;
            assert_eq!(read(&other)?.song_id, None, "{ext}");
            apply(&other, &id, &Enrichment::default())?;
            assert_eq!(read(&other)?.song_id, Some(id.clone()), "{ext}");
            assert_eq!(read(&other)?.title.as_deref(), Some("Else"), "{ext}");
        }
        Ok(())
    }
}
