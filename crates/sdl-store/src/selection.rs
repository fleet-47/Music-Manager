//! Selection (F14): the downloaded songs a destination is sent.

use std::collections::HashSet;
use std::path::PathBuf;

use rusqlite::{Connection, Params, params};
use sdl_core::{Format, LibraryId, SongId, SourceId};

use crate::sources::format_of_text;
use crate::{Store, StoreError};

/// What is sent: the whole library, or the songs of some sources.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SongSelection {
    /// Every downloaded song of the library.
    Whole,
    /// The downloaded songs these sources name, in this order.
    Sources(Vec<SourceId>),
}

/// A downloaded song with its file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectedSong {
    /// The song's ID.
    pub id: SongId,
    /// Its place: `<Album artist>/<Album>/<Title>` with no extension.
    pub place: PathBuf,
    /// Its file.
    pub file: PathBuf,
    /// The file's format.
    pub format: Format,
}

/// The songs a query gives, as selected songs.
fn songs(
    conn: &Connection,
    sql: &str,
    params: impl Params,
) -> Result<Vec<SelectedSong>, StoreError> {
    let mut query = conn.prepare(sql)?;
    let rows = query.query_map(params, |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, String>(3)?,
        ))
    })?;
    let mut found = Vec::new();
    for row in rows {
        let (uid, place, path, format) = row?;
        if let Some(format) = format_of_text(&format) {
            found.push(SelectedSong {
                id: SongId(uid),
                place: PathBuf::from(place),
                file: PathBuf::from(path),
                format,
            });
        }
    }
    Ok(found)
}

/// The songs `selection` names in `library` (its text), each once.
pub(crate) fn select_in(
    conn: &Connection,
    library: &str,
    selection: &SongSelection,
) -> Result<Vec<SelectedSong>, StoreError> {
    match selection {
        SongSelection::Whole => songs(
            conn,
            "SELECT uid, place, path, format FROM song
             WHERE library = ?1 AND state = 'downloaded' AND path IS NOT NULL ORDER BY n",
            [library],
        ),
        SongSelection::Sources(sources) => {
            let mut seen = HashSet::new();
            let mut chosen = Vec::new();
            for source in sources {
                let named = songs(
                    conn,
                    "SELECT song.uid, song.place, song.path, song.format
                     FROM membership JOIN song ON song.n = membership.song
                     WHERE membership.library = ?1 AND membership.source = ?2
                       AND song.state = 'downloaded' AND song.path IS NOT NULL
                     ORDER BY membership.position",
                    params![library, source.0],
                )?;
                for song in named {
                    if seen.insert(song.id.clone()) {
                        chosen.push(song);
                    }
                }
            }
            Ok(chosen)
        }
    }
}

impl Store {
    /// The downloaded songs `selection` names in `library`, each once, with their files.
    ///
    /// # Errors
    /// SQLite refused.
    pub fn select(
        &self,
        library: &LibraryId,
        selection: &SongSelection,
    ) -> Result<Vec<SelectedSong>, StoreError> {
        let library = String::from(library.clone());
        self.with(|conn| select_in(conn, &library, selection))
    }
}
