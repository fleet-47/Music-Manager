//! Bringing the store in line with the files seen in a library (F14).

use std::path::{Path, PathBuf};

use rusqlite::{OptionalExtension, Transaction, params};
use sdl_core::{Format, LibraryId, SongId, SongSource, WantedSong};
use uuid::Uuid;

use crate::listing::lose_file;
use crate::sql::{maybe_unsigned, signed};
use crate::{Store, StoreError};

/// A file the store knows, with the size and date it had when it was last read. A file the
/// store was told of before its size and date were read has size 0 and date 0.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnownFile {
    /// The file's path.
    pub path: PathBuf,
    /// Its size in bytes.
    pub size: u64,
    /// Its modified time, seconds since the Unix epoch.
    pub modified: u64,
}

/// What a file's tags say (read by `sdl-library`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileTags {
    /// The song ID it carries, when `sdl` tagged it.
    pub song_id: Option<SongId>,
    /// Title.
    pub title: String,
    /// Artists.
    pub artists: Vec<String>,
    /// Album.
    pub album: Option<String>,
    /// Whether it has a genre.
    pub has_genre: bool,
}

/// A file seen in a library's folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeenFile {
    /// The file's path, under the library's folder.
    pub path: PathBuf,
    /// Its size in bytes.
    pub size: u64,
    /// Its modified time, seconds since the Unix epoch.
    pub modified: u64,
    /// Its tags; `None` for a file that is unchanged since [`Store::known_files`] said so.
    pub tags: Option<FileTags>,
}

/// A path's place: relative to the library's folder, without the extension, as text.
fn place_text(path: &Path, root: &Path) -> Option<String> {
    let relative = path.strip_prefix(root).ok()?.with_extension("");
    let parts: Vec<String> = relative
        .components()
        .map(|part| part.as_os_str().to_string_lossy().into_owned())
        .collect();
    Some(parts.join("/"))
}

/// Makes song `n` downloaded, held in `file`. When the file's tags were read, its genre is *has*
/// when it has one; otherwise *none found* stays and anything else is *waiting*.
fn mark_downloaded(
    tx: &Transaction<'_>,
    n: i64,
    file: &SeenFile,
    format: Format,
) -> Result<(), StoreError> {
    let has_genre = file.tags.as_ref().map(|tags| tags.has_genre);
    tx.execute(
        "UPDATE song SET state = 'downloaded', path = ?2, format = ?3, size = ?4, modified = ?5,
                genre = CASE ?6
                    WHEN 1 THEN 'has'
                    WHEN 0 THEN CASE WHEN genre = 'none' THEN 'none' ELSE 'waiting' END
                    ELSE COALESCE(genre, 'waiting') END,
                reason = NULL, candidates = NULL, route_kind = NULL, route_url = NULL,
                decided = 0
         WHERE n = ?1",
        params![
            n,
            file.path.to_string_lossy(),
            format.extension(),
            signed(file.size),
            signed(file.modified),
            has_genre
        ],
    )?;
    Ok(())
}

/// A new downloaded row for a file the store had no song for, made from its tags and named by
/// no source. It is known by a key of its own, made from its place.
fn new_downloaded(
    tx: &Transaction<'_>,
    library: &str,
    place: &str,
    file: &SeenFile,
    format: Format,
    tags: &FileTags,
) -> Result<Option<i64>, StoreError> {
    let key = format!("file:{place}");
    let wanted = WantedSong {
        source: SongSource::Link {
            item_url: key.clone(),
            video_id: String::new(),
        },
        title: tags.title.clone(),
        artists: tags.artists.clone(),
        album: tags.album.clone(),
        album_artist: None,
        track_number: None,
        disc_number: None,
        date: None,
        isrc: None,
        duration: None,
        cover_url: None,
    };
    let added = tx.execute(
        "INSERT INTO song (uid, library, place, place_key, wanted, state, genre, path, format,
                           size, modified)
         VALUES (?1, ?2, ?3, ?4, ?5, 'downloaded', ?6, ?7, ?8, ?9, ?10)
         ON CONFLICT DO NOTHING",
        params![
            Uuid::new_v4().to_string(),
            library,
            place,
            place.to_lowercase(),
            toml::to_string(&wanted)?,
            if tags.has_genre { "has" } else { "waiting" },
            file.path.to_string_lossy(),
            format.extension(),
            signed(file.size),
            signed(file.modified)
        ],
    )?;
    if added == 0 {
        return Ok(None);
    }
    let n = tx.last_insert_rowid();
    tx.execute(
        "INSERT OR IGNORE INTO song_key (library, key, song) VALUES (?1, ?2, ?3)",
        params![library, key, n],
    )?;
    Ok(Some(n))
}

/// The first row number a query finds.
fn find(
    tx: &Transaction<'_>,
    sql: &str,
    params: impl rusqlite::Params,
) -> Result<Option<i64>, StoreError> {
    Ok(tx
        .query_row(sql, params, |row| row.get::<_, i64>(0))
        .optional()?)
}

impl Store {
    /// The files the store knows in `library`, with their sizes and dates, so that the caller
    /// reads tags only for new or changed files.
    ///
    /// # Errors
    /// SQLite refused.
    pub fn known_files(&self, library: &LibraryId) -> Result<Vec<KnownFile>, StoreError> {
        let library = String::from(library.clone());
        self.with(|conn| {
            let mut query = conn.prepare(
                "SELECT path, size, modified FROM song
                 WHERE library = ?1 AND state = 'downloaded' AND path IS NOT NULL ORDER BY path",
            )?;
            let rows = query.query_map([&library], |row| {
                Ok(KnownFile {
                    path: PathBuf::from(row.get::<_, String>(0)?),
                    size: maybe_unsigned(row, 1)?.unwrap_or_default(),
                    modified: maybe_unsigned(row, 2)?.unwrap_or_default(),
                })
            })?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        })
    }

    /// Brings `library` in line with the `files` seen under its folder `root`.
    ///
    /// # Errors
    /// SQLite refused.
    pub fn reconcile(
        &self,
        library: &LibraryId,
        root: &Path,
        files: &[SeenFile],
    ) -> Result<(), StoreError> {
        let library = String::from(library.clone());
        self.with(|conn| {
            let tx = conn.transaction()?;
            let name = root.file_name().map_or_else(
                || library.clone(),
                |name| name.to_string_lossy().into_owned(),
            );
            tx.execute(
                "INSERT OR IGNORE INTO library (id, name) VALUES (?1, ?2)",
                params![library, name],
            )?;
            let mut touched = Vec::new();
            for file in files {
                let (Some(place), Some(format)) =
                    (place_text(&file.path, root), Format::of(&file.path))
                else {
                    continue;
                };
                let by_id = match file.tags.as_ref().and_then(|tags| tags.song_id.as_ref()) {
                    Some(id) => find(
                        &tx,
                        "SELECT n FROM song WHERE uid = ?1 AND library = ?2",
                        params![id.0, library],
                    )?,
                    None => None,
                };
                let found = match by_id {
                    Some(n) => Some(n),
                    None => match find(
                        &tx,
                        "SELECT n FROM song WHERE library = ?1 AND state = 'downloaded'
                           AND path = ?2",
                        params![library, file.path.to_string_lossy()],
                    )? {
                        Some(n) => Some(n),
                        None => find(
                            &tx,
                            "SELECT n FROM song WHERE library = ?1 AND place_key = ?2
                               AND state IN ('wanted', 'held', 'failed')",
                            params![library, place.to_lowercase()],
                        )?,
                    },
                };
                if let Some(n) = found {
                    mark_downloaded(&tx, n, file, format)?;
                    touched.push(n);
                } else if let Some(tags) = &file.tags {
                    touched.extend(new_downloaded(&tx, &library, &place, file, format, tags)?);
                }
            }
            let unseen = {
                let mut query =
                    tx.prepare("SELECT n FROM song WHERE library = ?1 AND state = 'downloaded'")?;
                query
                    .query_map([&library], |row| row.get::<_, i64>(0))?
                    .collect::<Result<Vec<_>, _>>()?
            };
            for n in unseen.into_iter().filter(|n| !touched.contains(n)) {
                lose_file(&tx, n)?;
            }
            tx.commit()?;
            Ok(())
        })
    }
}
