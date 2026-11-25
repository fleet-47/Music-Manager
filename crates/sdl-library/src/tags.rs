//! Tags (F6): one `lofty` write of the song's own tags and ID to the temp file before it lands,
//! and reading what reconcile needs from a file.

use std::io::Cursor;
use std::path::Path;
use std::time::Duration;

use lofty::config::{ParseOptions, WriteOptions};
use lofty::file::{AudioFile as _, FileType, TaggedFileExt};
use lofty::id3::v2::Id3v2Tag;
use lofty::io::FileLike;
use lofty::mp4::{Atom, AtomData, AtomIdent, Ilst, Mp4File};
use lofty::mpeg::MpegFile;
use lofty::ogg::{OpusFile, tag::VorbisComments};
use lofty::picture::{Picture, PictureType};
use lofty::tag::{Accessor, ItemKey, Tag, TagExt};
use sdl_core::{Library, Place, SongId, WantedSong};

use crate::LibraryError;

/// How long a cover download may take, from connecting to the last byte (F6).
const COVER_TIMEOUT: Duration = Duration::from_secs(20);

/// Whether a written file carries the song's cover (F6).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cover {
    /// The cover is stored as the front cover.
    Stored,
    /// The song has no cover: it has no cover URL, the download failed or timed out, or the image
    /// is one the tag library cannot store. Every other tag was still written.
    Missing,
}

/// The cover image at `url`, giving up after 20 seconds.
async fn fetch_cover(url: &str) -> Result<Picture, Box<dyn std::error::Error + Send + Sync>> {
    let bytes = reqwest::Client::builder()
        .timeout(COVER_TIMEOUT)
        .build()?
        .get(url)
        .send()
        .await?
        .error_for_status()?
        .bytes()
        .await?;
    let mut picture = Picture::from_reader(&mut Cursor::new(bytes))?;
    picture.set_pic_type(PictureType::CoverFront);
    Ok(picture)
}

/// Write the song's own tags and its cover (downloaded from `song.cover_url`, giving up after 20
/// seconds) to the temp `file` in one write, before it lands. Genre and totals are not written
/// here: they come later ([`add_enrichment`]). A cover that cannot be downloaded or stored leaves
/// the song without one ([`Cover::Missing`]); the other tags are still written.
///
/// # Errors
/// The file cannot be read or written.
pub async fn tag(file: &Path, song: &WantedSong, id: &SongId) -> Result<Cover, LibraryError> {
    let picture = match &song.cover_url {
        Some(url) => fetch_cover(url).await.ok(),
        None => None,
    };
    let tag_err = |message: String| LibraryError::Tag {
        path: file.to_path_buf(),
        message,
    };
    let mut tagged = lofty::read_from_path(file).map_err(|e| tag_err(e.to_string()))?;
    let tag_type = tagged.primary_tag_type();
    if tagged.primary_tag().is_none() {
        tagged.insert_tag(Tag::new(tag_type));
    }
    let tag = tagged
        .primary_tag_mut()
        .ok_or_else(|| tag_err("no writable tag".to_owned()))?;
    fill_tag(tag, song);
    let cover = if let Some(picture) = picture {
        tag.remove_picture_type(PictureType::CoverFront);
        tag.push_picture(picture);
        Cover::Stored
    } else {
        Cover::Missing
    };
    let tag = tag.clone();
    let file_type = tagged.file_type();
    let mut target = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(file)
        .map_err(|e| tag_err(e.to_string()))?;
    save_with_id(tag, file_type, id, &mut target).map_err(tag_err)?;
    Ok(cover)
}

/// What a file says about its song (F6).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FileTags {
    /// The song's ID, when `sdl` tagged the file.
    pub song_id: Option<SongId>,
    /// Title.
    pub title: Option<String>,
    /// Artists, in the file's order.
    pub artists: Vec<String>,
    /// Album.
    pub album: Option<String>,
    /// Whether the file has a genre.
    pub has_genre: bool,
}

/// Read a file's song ID, title, artists, album and whether it has a genre.
///
/// # Errors
/// The file cannot be read.
pub fn read(file: &Path) -> Result<FileTags, LibraryError> {
    let tag_err = |message: String| LibraryError::Tag {
        path: file.to_path_buf(),
        message,
    };
    let tagged = lofty::read_from_path(file).map_err(|e| tag_err(e.to_string()))?;
    let song_id = native_song_id(file, tagged.file_type()).map_err(tag_err)?;
    let Some(tag) = tagged.primary_tag().or_else(|| tagged.first_tag()) else {
        return Ok(FileTags {
            song_id,
            ..FileTags::default()
        });
    };
    Ok(FileTags {
        song_id,
        title: tag.title().map(std::borrow::Cow::into_owned),
        artists: tag
            .get_strings(ItemKey::TrackArtist)
            .map(str::to_owned)
            .collect(),
        album: tag.album().map(std::borrow::Cow::into_owned),
        has_genre: tag.genre().is_some_and(|genre| !genre.trim().is_empty()),
    })
}

/// The song ID stored in the file's own tag, where its format keeps it.
fn native_song_id(file: &Path, file_type: FileType) -> Result<Option<SongId>, String> {
    let mut handle = std::fs::File::open(file).map_err(|e| e.to_string())?;
    let options = ParseOptions::new();
    let id = match file_type {
        FileType::Opus => OpusFile::read_from(&mut handle, options)
            .map_err(|e| e.to_string())?
            .vorbis_comments()
            .get(SONG_ID_KEY)
            .map(str::to_owned),
        FileType::Mp4 => Mp4File::read_from(&mut handle, options)
            .map_err(|e| e.to_string())?
            .ilst()
            .and_then(|ilst| ilst.get(&itunes_ident()))
            .and_then(|atom| {
                atom.data().find_map(|data| match data {
                    AtomData::UTF8(text) => Some(text.clone()),
                    _ => None,
                })
            }),
        FileType::Mpeg => MpegFile::read_from(&mut handle, options)
            .map_err(|e| e.to_string())?
            .id3v2()
            .and_then(|id3| id3.get_user_text(SONG_ID_KEY))
            .map(str::to_owned),
        _ => None,
    };
    Ok(id.map(SongId))
}

/// The name the song's ID is stored under (F6): a Vorbis comment, a freeform MP4 atom's name or a
/// `TXXX` frame's description.
const SONG_ID_KEY: &str = "SDL_ID";

/// The MP4 atom `----:com.apple.iTunes:SDL_ID`.
fn itunes_ident() -> AtomIdent<'static> {
    AtomIdent::Freeform {
        mean: "com.apple.iTunes".into(),
        name: SONG_ID_KEY.into(),
    }
}

/// Save `tag` into `target` as the file's own tag with the song ID added, where the format keeps
/// the ID.
pub(crate) fn save_with_id<F: FileLike>(
    tag: Tag,
    file_type: FileType,
    id: &SongId,
    target: &mut F,
) -> Result<(), String> {
    match file_type {
        FileType::Opus => {
            let mut comments = VorbisComments::from(tag);
            comments.insert(SONG_ID_KEY.to_owned(), id.0.clone());
            comments.save_to(target, WriteOptions::default())
        }
        FileType::Mp4 => {
            let mut ilst = Ilst::from(tag);
            ilst.insert(Atom::new(itunes_ident(), AtomData::UTF8(id.0.clone())));
            ilst.save_to(target, WriteOptions::default())
        }
        FileType::Mpeg => {
            let mut id3 = Id3v2Tag::from(tag);
            id3.insert_user_text(SONG_ID_KEY.to_owned(), id.0.clone());
            id3.save_to(target, WriteOptions::default())
        }
        _ => tag.save_to(target, WriteOptions::default()),
    }
    .map_err(|e| e.to_string())
}

/// Set the song's own fields on `tag` (F6, at landing); a field the song lacks leaves its tag unset.
fn fill_tag(tag: &mut Tag, song: &WantedSong) {
    tag.set_title(song.title.clone());
    if let Some(album) = &song.album {
        tag.set_album(album.clone());
    }
    tag.remove_artist();
    for artist in &song.artists {
        tag.push(lofty::tag::TagItem::new(
            ItemKey::TrackArtist,
            lofty::tag::ItemValue::Text(artist.clone()),
        ));
    }
    if let Some(album_artist) = &song.album_artist {
        tag.insert_text(ItemKey::AlbumArtist, album_artist.clone());
    }
    if let Some(number) = song.track_number {
        tag.set_track(number);
    }
    if let Some(number) = song.disc_number {
        tag.set_disk(number);
    }
    if let Some(date) = &song.date {
        tag.insert_text(ItemKey::RecordingDate, date.clone());
    }
    if let Some(isrc) = &song.isrc {
        tag.insert_text(ItemKey::Isrc, isrc.clone());
    }
}

/// Where a file that carries tags belongs in `library` (F10, F12, From device):
/// album artist (else first artist), album (else `Singles`) and title from its tags, by
/// [`Place::new`], with the file's stem as the ID fallback. `None` when the file has no title or
/// no artist tag; the caller then files it under `Unsorted` (F10).
///
/// # Errors
/// [`LibraryError::Tag`] when the file cannot be read.
pub fn place_from_tags(file: &Path, library: &Library) -> Result<Option<Place>, LibraryError> {
    let tagged = lofty::read_from_path(file).map_err(|e| LibraryError::Tag {
        path: file.to_path_buf(),
        message: e.to_string(),
    })?;
    let Some(tag) = tagged.primary_tag().or_else(|| tagged.first_tag()) else {
        return Ok(None);
    };
    let text = |key| {
        tag.get_strings(key)
            .map(str::trim)
            .find(|value| !value.is_empty())
    };
    let Some(title) = text(ItemKey::TrackTitle) else {
        return Ok(None);
    };
    let Some(artist) = text(ItemKey::AlbumArtist).or_else(|| text(ItemKey::TrackArtist)) else {
        return Ok(None);
    };
    let stem = file
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    Ok(Some(Place::new(
        library,
        artist,
        text(ItemKey::AlbumTitle),
        title,
        &stem,
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::{TestResult, lib, make_audio, make_cover, make_song, serve_once};
    use sdl_core::SongSource;

    fn wanted(source: SongSource) -> WantedSong {
        WantedSong {
            source,
            title: "Blue in Green".into(),
            artists: vec!["Miles Davis".into(), "Bill Evans".into()],
            album: Some("Kind of Blue".into()),
            album_artist: Some("Miles Davis".into()),
            track_number: Some(3),
            disc_number: Some(1),
            date: Some("1959-08-17".into()),
            isrc: None,
            duration: None,
            cover_url: None,
        }
    }

    fn spotify() -> WantedSong {
        let mut song = wanted(SongSource::Spotify {
            track_id: "trk".into(),
        });
        song.isrc = Some("USSM15900001".into());
        song
    }

    fn link() -> WantedSong {
        wanted(SongSource::Link {
            item_url: "https://music.youtube.com/watch?v=abc".into(),
            video_id: "abc".into(),
            direct: true,
        })
    }

    fn read_tag(file: &Path) -> Result<Tag, Box<dyn std::error::Error>> {
        let tagged = lofty::read_from_path(file)?;
        Ok(tagged.primary_tag().ok_or("no tag")?.clone())
    }

    #[tokio::test]
    async fn tagging_an_opus_file_writes_the_song_id_and_reading_gives_it_back() -> TestResult {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("t.opus");
        make_audio(&file, 1)?;
        let id = SongId("0b9e6c1e-5d0a-4c53-9a53-3a1f2e7d4c10".into());
        tag(&file, &spotify(), &id).await?;
        assert_eq!(read(&file)?.song_id, Some(id));
        let probed = crate::testkit::probe(&file)?;
        assert_eq!(
            probed.get("tag:sdl_id").map(String::as_str),
            Some("0b9e6c1e-5d0a-4c53-9a53-3a1f2e7d4c10")
        );
        assert_eq!(
            probed.get("tag:title").map(String::as_str),
            Some("Blue in Green")
        );
        Ok(())
    }

    #[tokio::test]
    async fn reading_a_file_gives_its_song_id_title_artists_album_and_whether_it_has_a_genre()
    -> TestResult {
        let dir = tempfile::tempdir()?;
        for ext in ["opus", "m4a", "mp3"] {
            let file = dir.path().join(format!("t.{ext}"));
            make_audio(&file, 1)?;
            let id = SongId("0b9e6c1e-5d0a-4c53-9a53-3a1f2e7d4c10".into());
            tag(&file, &spotify(), &id).await?;
            assert_eq!(
                read(&file)?,
                FileTags {
                    song_id: Some(id),
                    title: Some("Blue in Green".into()),
                    artists: vec!["Miles Davis".into(), "Bill Evans".into()],
                    album: Some("Kind of Blue".into()),
                    has_genre: false,
                },
                "{ext}"
            );
            // A file `sdl` did not tag has no ID; this one has a genre.
            let other = dir.path().join(format!("other.{ext}"));
            make_song(&other, 1, "Else")?;
            assert_eq!(
                read(&other)?,
                FileTags {
                    song_id: None,
                    title: Some("Else".into()),
                    artists: vec!["The Artist".into()],
                    album: Some("The Album".into()),
                    has_genre: true,
                },
                "{ext}"
            );
        }
        Ok(())
    }

    #[tokio::test]
    async fn tagging_an_m4a_or_mp3_file_writes_the_song_id_in_its_own_place() -> TestResult {
        let id = SongId("0b9e6c1e-5d0a-4c53-9a53-3a1f2e7d4c10".into());
        let dir = tempfile::tempdir()?;
        let m4a = dir.path().join("t.m4a");
        make_audio(&m4a, 1)?;
        tag(&m4a, &spotify(), &id).await?;
        assert_eq!(read(&m4a)?.song_id, Some(id.clone()));
        let bytes = std::fs::read(&m4a)?;
        let has = |needle: &[u8]| bytes.windows(needle.len()).any(|w| w == needle);
        assert!(has(b"----"), "a freeform atom");
        assert!(has(b"com.apple.iTunes") && has(b"SDL_ID"));
        assert_eq!(
            crate::testkit::probe(&m4a)?
                .get("tag:title")
                .map(String::as_str),
            Some("Blue in Green")
        );

        let mp3 = dir.path().join("t.mp3");
        make_audio(&mp3, 1)?;
        tag(&mp3, &spotify(), &id).await?;
        assert_eq!(read(&mp3)?.song_id, Some(id));
        // ffprobe shows a TXXX frame by its description.
        assert_eq!(
            crate::testkit::probe(&mp3)?
                .get("tag:sdl_id")
                .map(String::as_str),
            Some("0b9e6c1e-5d0a-4c53-9a53-3a1f2e7d4c10")
        );
        Ok(())
    }

    #[tokio::test]
    async fn a_spotify_song_lands_with_its_own_tags_and_cover_and_no_genre() -> TestResult {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("t.opus");
        make_audio(&file, 1)?;
        let mut song = spotify();
        song.cover_url = Some(serve_once(make_cover(&dir.path().join("c.png"))?)?);
        assert_eq!(
            tag(&file, &song, &SongId("id".into())).await?,
            Cover::Stored
        );
        let tag = read_tag(&file)?;
        assert_eq!(tag.title().as_deref(), Some("Blue in Green"));
        assert_eq!(
            tag.get_strings(ItemKey::TrackArtist).collect::<Vec<_>>(),
            ["Miles Davis", "Bill Evans"]
        );
        assert_eq!(tag.album().as_deref(), Some("Kind of Blue"));
        assert_eq!(tag.get_string(ItemKey::AlbumArtist), Some("Miles Davis"));
        assert_eq!((tag.track(), tag.disk()), (Some(3), Some(1)));
        assert_eq!(tag.get_string(ItemKey::Isrc), Some("USSM15900001"));
        assert!(
            tag.get_string(ItemKey::RecordingDate)
                .is_some_and(|d| d.starts_with("1959"))
        );
        assert_eq!(
            tag.get_picture_type(PictureType::CoverFront)
                .map(|p| p.data().is_empty()),
            Some(false)
        );
        // What MusicBrainz supplies comes later.
        assert_eq!(
            (tag.genre(), tag.track_total(), tag.disk_total()),
            (None, None, None)
        );
        Ok(())
    }

    #[tokio::test]
    async fn a_link_song_is_tagged_from_its_own_fields() -> TestResult {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("t.opus");
        make_audio(&file, 1)?;
        let song = link();
        assert_eq!(
            tag(&file, &song, &SongId("id".into())).await?,
            Cover::Missing
        );
        let tag = read_tag(&file)?;
        assert_eq!(tag.title().as_deref(), Some("Blue in Green"));
        assert_eq!(tag.album().as_deref(), Some("Kind of Blue"));
        assert_eq!(tag.genre(), None);
        assert_eq!(tag.get_string(ItemKey::Isrc), None);
        assert_eq!(tag.track_total(), None);
        assert!(tag.get_picture_type(PictureType::CoverFront).is_none());
        Ok(())
    }

    #[tokio::test]
    async fn a_failed_cover_download_leaves_the_song_without_a_cover_but_tagged() -> TestResult {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("t.opus");
        make_audio(&file, 1)?;
        let mut song = link();
        song.cover_url = Some("http://127.0.0.1:1/none.png".into());
        let cover = tag(&file, &song, &SongId("id".into())).await?;
        assert_eq!(cover, Cover::Missing);
        let tag = read_tag(&file)?;
        assert_eq!(tag.title().as_deref(), Some("Blue in Green"));
        assert_eq!(tag.album().as_deref(), Some("Kind of Blue"));
        assert!(tag.get_picture_type(PictureType::CoverFront).is_none());
        Ok(())
    }

    #[tokio::test]
    async fn an_image_the_tag_library_cannot_store_leaves_the_song_without_a_cover() -> TestResult {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("t.opus");
        make_audio(&file, 1)?;
        let mut song = link();
        song.cover_url = Some(serve_once(b"not an image".to_vec())?);
        let cover = tag(&file, &song, &SongId("id".into())).await?;
        assert_eq!(cover, Cover::Missing);
        assert_eq!(read_tag(&file)?.title().as_deref(), Some("Blue in Green"));
        Ok(())
    }

    #[test]
    fn a_tagged_file_belongs_at_album_artist_album_title() -> TestResult {
        let dir = tempfile::tempdir()?;
        let root = dir.path().join("lib");
        let file = dir.path().join("x.opus");
        make_audio(&file, 1)?;
        let mut song = link();
        song.album_artist = None;
        let tagged = lofty::read_from_path(&file)?;
        let mut tag = Tag::new(tagged.primary_tag_type());
        fill_tag(&mut tag, &song);
        tag.save_to_path(&file, WriteOptions::default())?;
        let place = place_from_tags(&file, &lib(&root))?.ok_or("no place")?;
        // No album artist tag: the first artist.
        assert_eq!(place, Place::of(&lib(&root), &song));
        assert_eq!(
            place.path(sdl_core::Format::Opus),
            root.join("Miles Davis/Kind of Blue/Blue in Green.opus")
        );
        Ok(())
    }

    #[test]
    fn a_file_without_title_or_artist_has_no_place() -> TestResult {
        let dir = tempfile::tempdir()?;
        let bare = dir.path().join("bare.opus");
        make_audio(&bare, 1)?;
        assert_eq!(place_from_tags(&bare, &lib(dir.path()))?, None);
        let half = dir.path().join("half.opus");
        make_audio(&half, 1)?;
        let mut tag = Tag::new(lofty::read_from_path(&half)?.primary_tag_type());
        tag.set_title("Only a title".to_owned());
        tag.save_to_path(&half, WriteOptions::default())?;
        assert_eq!(place_from_tags(&half, &lib(dir.path()))?, None);
        let missing = place_from_tags(&dir.path().join("gone.opus"), &lib(dir.path()));
        assert!(matches!(missing, Err(LibraryError::Tag { .. })));
        Ok(())
    }
}
