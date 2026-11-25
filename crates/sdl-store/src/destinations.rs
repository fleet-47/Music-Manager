//! Destinations: what is remembered about each, and the songs it holds (F10, F14).

use rusqlite::{Connection, params};
use sdl_core::{
    Destination, DestinationChoice, DestinationId, DestinationKind, DestinationLine, LibraryId,
    SongId, SourceId,
};

use crate::selection::{SongSelection, select_in};
use crate::sql::{maybe_unsigned, signed, unsigned};
use crate::{Store, StoreError};

/// Why the songs a destination holds are being recorded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Holds {
    /// A scan or a plan looked at what is there.
    Scanned,
    /// A sync finished.
    Synced,
}

const fn kind_text(kind: DestinationKind) -> &'static str {
    match kind {
        DestinationKind::Player => "player",
        DestinationKind::Folder => "folder",
    }
}

/// The sources whose playlist files `stems` name, in the order given.
fn sources_of_playlists(
    conn: &Connection,
    library: &str,
    stems: &[String],
) -> Result<Vec<SourceId>, StoreError> {
    let mut found = Vec::new();
    for stem in stems {
        let mut query = conn.prepare(
            "SELECT id FROM source WHERE library = ?1 AND lower(file_name) = lower(?2 || '.m3u8')",
        )?;
        let ids = query
            .query_map(params![library, stem], |row| row.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        found.extend(ids.into_iter().map(SourceId));
    }
    Ok(found)
}

/// One line per remembered destination, in the order they were first remembered.
pub(crate) fn lines(conn: &Connection, library: &str) -> Result<Vec<DestinationLine>, StoreError> {
    let mut query = conn.prepare(
        "SELECT rowid, id, kind, name, choice, last_sync, last_scan FROM destination ORDER BY rowid",
    )?;
    let rows = query
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                maybe_unsigned(row, 5)?,
                maybe_unsigned(row, 6)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut lines = Vec::new();
    for (id, kind, name, choice, last_sync, last_scan) in rows {
        let choice: DestinationChoice = toml::from_str(&choice)?;
        let selection = if choice.what.whole_library {
            SongSelection::Whole
        } else {
            SongSelection::Sources(sources_of_playlists(conn, library, &choice.what.playlists)?)
        };
        let there: u64 = conn.query_row(
            "SELECT COUNT(*) FROM destination_song JOIN song ON song.n = destination_song.song
             WHERE destination_song.destination = ?1 AND song.library = ?2",
            params![id, library],
            |row| unsigned(row, 0),
        )?;
        lines.push(DestinationLine {
            destination: Destination {
                id: DestinationId(id),
                kind: if kind == "player" {
                    DestinationKind::Player
                } else {
                    DestinationKind::Folder
                },
                name,
            },
            plugged_in: false,
            format: choice.format,
            songs_in_selection: u64::try_from(select_in(conn, library, &selection)?.len())
                .unwrap_or(u64::MAX),
            songs_there: there,
            free_bytes: None,
            size_bytes: None,
            last_sync,
            last_scan,
        });
    }
    Ok(lines)
}

impl Store {
    /// Remembers a destination with its choices and the library last synced to it.
    ///
    /// # Errors
    /// SQLite refused.
    pub fn remember_destination(
        &self,
        destination: &Destination,
        choice: &DestinationChoice,
        last_library: Option<&LibraryId>,
    ) -> Result<(), StoreError> {
        let choice = toml::to_string(choice)?;
        let last_library = last_library.map(|library| String::from(library.clone()));
        self.with(|conn| {
            conn.execute(
                "INSERT INTO destination (id, kind, name, choice, library) VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT (id) DO UPDATE SET kind = ?2, name = ?3, choice = ?4, library = ?5",
                params![
                    destination.id.0,
                    kind_text(destination.kind),
                    destination.name,
                    choice,
                    last_library
                ],
            )?;
            Ok(())
        })
    }

    /// Records the songs a destination holds, with the time (seconds since the Unix epoch). A
    /// finished sync is also its last sync.
    ///
    /// # Errors
    /// SQLite refused.
    pub fn record_holds(
        &self,
        destination: &DestinationId,
        songs: &[SongId],
        at: u64,
        why: Holds,
    ) -> Result<(), StoreError> {
        self.with(|conn| {
            let tx = conn.transaction()?;
            tx.execute(
                "DELETE FROM destination_song WHERE destination = ?1",
                [&destination.0],
            )?;
            for song in songs {
                tx.execute(
                    "INSERT OR IGNORE INTO destination_song (destination, song)
                     SELECT ?1, n FROM song WHERE uid = ?2",
                    params![destination.0, song.0],
                )?;
            }
            tx.execute(
                "UPDATE destination SET last_scan = ?2,
                        last_sync = CASE ?3 WHEN 1 THEN ?2 ELSE last_sync END
                 WHERE id = ?1",
                params![destination.0, signed(at), why == Holds::Synced],
            )?;
            tx.commit()?;
            Ok(())
        })
    }
}
