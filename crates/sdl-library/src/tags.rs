//! Tags (F6): one `lofty` write of the song's own tags and ID to the temp file before it lands,
//! and reading what reconcile needs from a file.

use std::io::{Cursor, Seek as _};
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
use sdl_core::{SongId, WantedSong};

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

/// Add the song's ID to `file` and change nothing else: the file's own tag is edited where it
/// is, so every other tag, the cover and the audio stay as they were (F3's route *this file*).
///
/// # Errors
/// [`LibraryError::Tag`] when the file cannot be read or written, or is not an Opus, M4A or MP3
/// file.
pub fn add_id(file: &Path, id: &SongId) -> Result<(), LibraryError> {
    let tag_err = |message: String| LibraryError::Tag {
        path: file.to_path_buf(),
        message,
    };
    let file_type = lofty::read_from_path(file)
        .map_err(|e| tag_err(e.to_string()))?
        .file_type();
    let mut handle = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(file)
        .map_err(|e| tag_err(e.to_string()))?;
    let options = ParseOptions::new();
    match file_type {
        FileType::Opus => {
            let mut comments = OpusFile::read_from(&mut handle, options)
                .map_err(|e| tag_err(e.to_string()))?
                .vorbis_comments()
                .clone();
            comments.insert(SONG_ID_KEY.to_owned(), id.0.clone());
            handle.rewind().map_err(|e| tag_err(e.to_string()))?;
            comments.save_to(&mut handle, WriteOptions::default())
        }
        FileType::Mp4 => {
            let mut ilst = Mp4File::read_from(&mut handle, options)
                .map_err(|e| tag_err(e.to_string()))?
                .ilst()
                .cloned()
                .unwrap_or_default();
            ilst.insert(Atom::new(itunes_ident(), AtomData::UTF8(id.0.clone())));
            handle.rewind().map_err(|e| tag_err(e.to_string()))?;
            ilst.save_to(&mut handle, WriteOptions::default())
        }
        FileType::Mpeg => {
            let mut id3 = MpegFile::read_from(&mut handle, options)
                .map_err(|e| tag_err(e.to_string()))?
                .id3v2()
                .cloned()
                .unwrap_or_default();
            id3.insert_user_text(SONG_ID_KEY.to_owned(), id.0.clone());
            handle.rewind().map_err(|e| tag_err(e.to_string()))?;
            id3.save_to(&mut handle, WriteOptions::default())
        }
        other => return Err(tag_err(format!("{other:?} files cannot carry the song ID"))),
    }
    .map_err(|e| tag_err(e.to_string()))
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
    /// Album artist.
    pub album_artist: Option<String>,
    /// Track number on its disc.
    pub track_number: Option<u32>,
    /// Disc number.
    pub disc_number: Option<u32>,
    /// Release date as the file states it.
    pub date: Option<String>,
    /// ISRC.
    pub isrc: Option<String>,
    /// Length of the audio.
    pub duration: Option<Duration>,
}

/// Read a file's song ID, title, artists, album, album artist, track and disc numbers, date, ISRC,
/// duration and whether it has a genre. A field the file lacks is `None` (artists: empty).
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
    let duration = Some(tagged.properties().duration());
    let Some(tag) = tagged.primary_tag().or_else(|| tagged.first_tag()) else {
        return Ok(FileTags {
            song_id,
            duration,
            ..FileTags::default()
        });
    };
    let text = |key| tag.get_string(key).map(str::to_owned);
    Ok(FileTags {
        song_id,
        duration,
        album_artist: text(ItemKey::AlbumArtist),
        track_number: tag.track(),
        disc_number: tag.disk(),
        date: text(ItemKey::RecordingDate),
        isrc: text(ItemKey::Isrc),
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::{TestResult, make_audio, make_cover, make_song, serve_once};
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
            let file_tags = read(&file)?;
            assert_eq!(file_tags.song_id, Some(id), "{ext}");
            assert_eq!(file_tags.title.as_deref(), Some("Blue in Green"), "{ext}");
            assert_eq!(file_tags.artists, ["Miles Davis", "Bill Evans"], "{ext}");
            assert_eq!(file_tags.album.as_deref(), Some("Kind of Blue"), "{ext}");
            assert!(!file_tags.has_genre, "{ext}");
            // A file `sdl` did not tag has no ID; this one has a genre.
            let other = dir.path().join(format!("other.{ext}"));
            make_song(&other, 1, "Else")?;
            let other_tags = read(&other)?;
            assert_eq!(other_tags.song_id, None, "{ext}");
            assert_eq!(other_tags.title.as_deref(), Some("Else"), "{ext}");
            assert_eq!(other_tags.artists, ["The Artist"], "{ext}");
            assert_eq!(other_tags.album.as_deref(), Some("The Album"), "{ext}");
            assert!(other_tags.has_genre, "{ext}");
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
    fn adding_the_id_alone_keeps_every_other_tag_the_cover_and_the_audio() -> TestResult {
        let dir = tempfile::tempdir()?;
        let cover = make_cover(&dir.path().join("c.png"))?;
        for name in ["a.opus", "a.m4a", "a.mp3"] {
            let file = dir.path().join(name);
            make_song(&file, 1, "Blue in Green")?;
            let mut tag = read_tag(&file)?;
            let mut picture = Picture::from_reader(&mut Cursor::new(cover.clone()))?;
            picture.set_pic_type(PictureType::CoverFront);
            tag.push_picture(picture);
            tag.save_to_path(&file, WriteOptions::default())?;
            let before = crate::testkit::probe(&file)?;
            let id = SongId("0b9e6c1e-5d0a-4c53-9a53-3a1f2e7d4c10".into());
            add_id(&file, &id)?;
            assert_eq!(read(&file)?.song_id, Some(id), "{name}");
            let mut after = crate::testkit::probe(&file)?;
            let written = after.remove("tag:sdl_id");
            assert_eq!(
                written.as_deref(),
                Some("0b9e6c1e-5d0a-4c53-9a53-3a1f2e7d4c10"),
                "{name}"
            );
            for key in [
                "codec_name",
                "sample_rate",
                "channels",
                "tag:title",
                "tag:artist",
                "tag:album",
                "tag:genre",
            ] {
                assert_eq!(after.get(key), before.get(key), "{name} {key}");
            }
            let tag = read_tag(&file)?;
            assert_eq!(tag.track(), Some(3), "{name}");
            assert_eq!(tag.track_total(), Some(12), "{name}");
            assert_eq!(tag.pictures().len(), 1, "{name}");
            assert_eq!(tag.pictures()[0].data(), cover.as_slice(), "{name}");
        }
        Ok(())
    }

    #[test]
    fn reading_a_file_for_import_gives_everything_a_wanted_song_takes() -> TestResult {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("i.opus");
        make_song(&file, 2, "Blue in Green")?;
        let mut tag = read_tag(&file)?;
        tag.set_disk(2);
        tag.insert_text(ItemKey::RecordingDate, "1959-08-17".to_owned());
        tag.insert_text(ItemKey::Isrc, "USSM15900001".to_owned());
        tag.save_to_path(&file, WriteOptions::default())?;
        let read = read(&file)?;
        assert_eq!(read.title.as_deref(), Some("Blue in Green"));
        assert_eq!(read.artists, ["The Artist"]);
        assert_eq!(read.album.as_deref(), Some("The Album"));
        assert_eq!(read.album_artist.as_deref(), Some("The Album Artist"));
        assert_eq!(read.track_number, Some(3));
        assert_eq!(read.disc_number, Some(2));
        assert_eq!(read.date.as_deref(), Some("1959-08-17"));
        assert_eq!(read.isrc.as_deref(), Some("USSM15900001"));
        let seconds = read.duration.ok_or("no duration")?.as_secs_f64();
        assert!((1.9..=2.1).contains(&seconds), "{seconds}");
        Ok(())
    }

    #[test]
    fn a_file_with_no_title_or_no_artist_says_so() -> TestResult {
        let dir = tempfile::tempdir()?;
        let bare = dir.path().join("bare.opus");
        make_audio(&bare, 1)?;
        let read_bare = read(&bare)?;
        assert_eq!(read_bare.title, None);
        assert_eq!(read_bare.artists, Vec::<String>::new());
        let half = dir.path().join("half.opus");
        make_audio(&half, 1)?;
        let mut tag = Tag::new(lofty::read_from_path(&half)?.primary_tag_type());
        tag.set_title("Only a title".to_owned());
        tag.save_to_path(&half, WriteOptions::default())?;
        let read_half = read(&half)?;
        assert_eq!(read_half.title.as_deref(), Some("Only a title"));
        assert_eq!(read_half.artists, Vec::<String>::new());
        Ok(())
    }
}
