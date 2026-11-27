//! A library's sources: their ticks, names and playlist file names, and the keys they have
//! delivered (F14).

use rusqlite::{Transaction, params};
use std::path::PathBuf;

use sdl_core::{Format, LibraryId, Playlist, Source, SourceId, SourceKind};

use crate::listing::{kind_of_text, kind_text};
use crate::{Store, StoreError};

/// A source of a library as the store remembers it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceInfo {
    /// The source.
    pub source: Source,
    /// Whether it is ticked, so that its songs count and it is synced.
    pub ticked: bool,
    /// Its playlist file's name (F7); none for the single-links source.
    pub file_name: Option<String>,
}

/// A song of a source, as its playlist file names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaylistSong {
    /// Its place: `<Album artist>/<Album>/<Title>` with no extension.
    pub place: PathBuf,
    /// Its file's real format when it is downloaded.
    pub format: Option<Format>,
}

/// A source's songs in order, and the name of its playlist file (F7).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaylistSongs {
    /// The playlist file's name, `<name>.m3u8`.
    pub file_name: String,
    /// The songs, in the source's order.
    pub songs: Vec<PlaylistSong>,
}

/// The format a stored extension names.
pub(crate) fn format_of_text(text: &str) -> Option<Format> {
    match text {
        "opus" => Some(Format::Opus),
        "mp3" => Some(Format::Mp3),
        "m4a" => Some(Format::M4a),
        _ => None,
    }
}

/// Saves `source` for `library`, ticked when it is new; a known source takes the kind and name
/// it is saved with and keeps its tick and its playlist file's name.
pub(crate) fn save_source(
    tx: &Transaction<'_>,
    library: &str,
    source: &Source,
) -> Result<(), StoreError> {
    let plain = Playlist::file_name(&source.name, &source.id.0);
    let taken: bool = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM source WHERE library = ?1 AND id <> ?2
                        AND lower(file_name) = lower(?3))",
        params![library, source.id.0, plain],
        |row| row.get(0),
    )?;
    // Asked twice with the same name, the second answer is the one made unique with the ID.
    let unique = Playlist::file_names(&[
        (source.name.as_str(), source.id.0.as_str()),
        (source.name.as_str(), source.id.0.as_str()),
    ])
    .pop()
    .unwrap_or_else(|| plain.clone());
    // A source named by its own ID is a placeholder (the import knows a ticked list's ID but not
    // its name yet): its playlist file is named once the listing gives the real name.
    let named = source.kind != SourceKind::SingleLinks && source.name != source.id.0;
    let file_name = named.then_some(if taken { unique } else { plain });
    tx.execute(
        "INSERT INTO source (library, id, kind, name, file_name, address)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT (library, id) DO UPDATE SET
            kind = ?3, name = ?4, file_name = COALESCE(file_name, ?5),
            address = COALESCE(?6, address)",
        params![
            library,
            source.id.0,
            kind_text(source.kind),
            source.name,
            file_name,
            source.address
        ],
    )?;
    Ok(())
}

impl Store {
    /// Saves which of a library's sources are ticked: `ticked` are, every other listed source of
    /// the library is not. A collected source is never changed by it. A source not known yet is saved.
    ///
    /// # Errors
    /// SQLite refused.
    pub fn set_ticks(&self, library: &LibraryId, ticked: &[Source]) -> Result<(), StoreError> {
        let library = String::from(library.clone());
        self.with(|conn| {
            let tx = conn.transaction()?;
            tx.execute(
                "UPDATE source SET ticked = 0 WHERE library = ?1 AND kind NOT IN (?2, ?3)",
                params![
                    library,
                    kind_text(SourceKind::SingleLinks),
                    kind_text(SourceKind::Player)
                ],
            )?;
            for source in ticked {
                save_source(&tx, &library, source)?;
                tx.execute(
                    "UPDATE source SET ticked = 1 WHERE library = ?1 AND id = ?2",
                    params![library, source.id.0],
                )?;
            }
            tx.commit()?;
            Ok(())
        })
    }

    /// A library's sources, in the order they were first seen.
    ///
    /// # Errors
    /// SQLite refused.
    pub fn sources(&self, library: &LibraryId) -> Result<Vec<SourceInfo>, StoreError> {
        let library = String::from(library.clone());
        self.with(|conn| {
            let mut query = conn.prepare(
                "SELECT id, kind, name, ticked, file_name, address FROM source
                 WHERE library = ?1 ORDER BY rowid",
            )?;
            let rows = query.query_map([&library], |row| {
                Ok(SourceInfo {
                    source: Source {
                        id: SourceId(row.get(0)?),
                        kind: kind_of_text(&row.get::<_, String>(1)?),
                        name: row.get(2)?,
                        address: row.get(5)?,
                    },
                    ticked: row.get(3)?,
                    file_name: row.get(4)?,
                })
            })?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        })
    }

    /// Every key the songs of `source` are known by, in the source's order.
    ///
    /// # Errors
    /// SQLite refused.
    pub fn delivered_keys(
        &self,
        library: &LibraryId,
        source: &SourceId,
    ) -> Result<Vec<String>, StoreError> {
        let library = String::from(library.clone());
        self.with(|conn| {
            let mut query = conn.prepare(
                "SELECT song_key.key FROM membership
                 JOIN song_key ON song_key.song = membership.song
                              AND song_key.library = membership.library
                 WHERE membership.library = ?1 AND membership.source = ?2
                 ORDER BY membership.position, song_key.rowid",
            )?;
            let rows = query.query_map(params![library, source.0], |row| row.get(0))?;
            Ok(rows.collect::<Result<Vec<String>, _>>()?)
        })
    }

    /// A source's songs in order, each with its place and, when downloaded, its real extension,
    /// and the name of its playlist file.
    ///
    /// # Errors
    /// SQLite refused.
    pub fn source_songs(
        &self,
        library: &LibraryId,
        source: &SourceId,
    ) -> Result<PlaylistSongs, StoreError> {
        let library = String::from(library.clone());
        self.with(|conn| {
            let file_name: Option<String> = conn.query_row(
                "SELECT file_name FROM source WHERE library = ?1 AND id = ?2",
                params![library, source.0],
                |row| row.get(0),
            )?;
            let mut query = conn.prepare(
                "SELECT song.place, song.format FROM membership JOIN song ON song.n = membership.song
                 WHERE membership.library = ?1 AND membership.source = ?2
                 ORDER BY membership.position",
            )?;
            let rows = query.query_map(params![library, source.0], |row| {
                Ok(PlaylistSong {
                    place: PathBuf::from(row.get::<_, String>(0)?),
                    format: row
                        .get::<_, Option<String>>(1)?
                        .and_then(|text| format_of_text(&text)),
                })
            })?;
            Ok(PlaylistSongs {
                file_name: file_name.unwrap_or_default(),
                songs: rows.collect::<Result<Vec<_>, _>>()?,
            })
        })
    }
}
