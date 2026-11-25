//! The state (F11): everything the screen shows, in one read.

use rusqlite::Connection;
use sdl_core::{
    DestinationsCard, ErrorInfo, LibraryCard, LibraryGenres, LibraryId, LibrarySummary, SongList,
    SourceCounts, SourceId, SourceLine, SourcesCard, State, WantedSong,
};

use crate::destinations;
use crate::listing::kind_of_text;
use crate::review::{attention_in, held_in};
use crate::session::{self, SongsOpen};
use crate::sql::{maybe_unsigned, unsigned};
use crate::{Store, StoreError};

/// A genre state's songs, summed.
fn genres(conn: &Connection, library: &str) -> Result<LibraryGenres, StoreError> {
    let mut found = LibraryGenres::default();
    let mut query = conn.prepare(
        "SELECT genre, COUNT(*) FROM song WHERE library = ?1 AND state = 'downloaded' GROUP BY genre",
    )?;
    let rows = query.query_map([library], |row| {
        Ok((row.get::<_, Option<String>>(0)?, unsigned(row, 1)?))
    })?;
    for row in rows {
        match row? {
            (Some(genre), count) if genre == "has" => found.has = count,
            (Some(genre), count) if genre == "none" => found.none_found = count,
            (_, count) => found.waiting = found.waiting.saturating_add(count),
        }
    }
    Ok(found)
}

/// Adds one state's `count` to `counts`.
fn tally(counts: &mut SourceCounts, state: &str, count: u64) {
    match state {
        "downloaded" => counts.downloaded = count,
        "held" => counts.held = count,
        "failed" => counts.failed = count,
        _ => counts.queued = counts.queued.saturating_add(count),
    }
}

/// One line per ticked source, in the order the sources were first seen.
fn source_lines(conn: &Connection, library: &str) -> Result<Vec<SourceLine>, StoreError> {
    let mut query = conn.prepare(
        "SELECT id, kind, name, last_sync,
                EXISTS (SELECT 1 FROM listing WHERE listing.library = source.library
                        AND listing.source = source.id)
         FROM source WHERE library = ?1 AND ticked = 1 ORDER BY rowid",
    )?;
    let sources = query
        .query_map([library], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                maybe_unsigned(row, 3)?,
                row.get::<_, bool>(4)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut lines = Vec::new();
    for (id, kind, name, last_sync, being_listed) in sources {
        let mut counts = SourceCounts::default();
        let mut by_state = conn.prepare(
            "SELECT song.state, COUNT(*) FROM membership JOIN song ON song.n = membership.song
             WHERE membership.library = ?1 AND membership.source = ?2 GROUP BY song.state",
        )?;
        let rows = by_state.query_map([library, id.as_str()], |row| {
            Ok((row.get::<_, String>(0)?, unsigned(row, 1)?))
        })?;
        for row in rows {
            let (state, count) = row?;
            tally(&mut counts, &state, count);
        }
        lines.push(SourceLine {
            id: SourceId(id),
            kind: kind_of_text(&kind),
            name,
            counts,
            last_sync,
            being_listed,
        });
    }
    Ok(lines)
}

/// The songs named by a ticked source, by state.
fn source_counts(conn: &Connection, library: &str) -> Result<SourceCounts, StoreError> {
    let mut counts = SourceCounts::default();
    let mut query = conn.prepare(
        "SELECT song.state, COUNT(*) FROM song WHERE song.library = ?1 AND EXISTS (
             SELECT 1 FROM membership JOIN source
               ON source.library = membership.library AND source.id = membership.source
             WHERE membership.song = song.n AND source.ticked = 1)
         GROUP BY song.state",
    )?;
    let rows = query.query_map([library], |row| {
        Ok((row.get::<_, String>(0)?, unsigned(row, 1)?))
    })?;
    for row in rows {
        let (state, count) = row?;
        tally(&mut counts, &state, count);
    }
    Ok(counts)
}

/// The songs the download stage holds in `library`, oldest first.
fn in_hand(conn: &Connection, library: &str) -> Result<Vec<WantedSong>, StoreError> {
    let mut query = conn.prepare(
        "SELECT song.wanted FROM song JOIN in_hand ON in_hand.song = song.n
         WHERE song.library = ?1 AND in_hand.stage = 'download' ORDER BY song.n",
    )?;
    let rows = query.query_map([library], |row| row.get::<_, String>(0))?;
    let mut songs = Vec::new();
    for row in rows {
        songs.push(toml::from_str(&row?)?);
    }
    Ok(songs)
}

/// The song the genre stage holds in `library`.
fn genre_in_hand(conn: &Connection, library: &str) -> Result<Option<WantedSong>, StoreError> {
    let mut query = conn.prepare(
        "SELECT song.wanted FROM song JOIN in_hand ON in_hand.song = song.n
         WHERE song.library = ?1 AND in_hand.stage = 'genre' ORDER BY song.n LIMIT 1",
    )?;
    let mut rows = query.query_map([library], |row| row.get::<_, String>(0))?;
    match rows.next() {
        Some(text) => Ok(Some(toml::from_str(&text?)?)),
        None => Ok(None),
    }
}

/// Every library with songs, and its song total.
fn libraries(conn: &Connection) -> Result<Vec<LibrarySummary>, StoreError> {
    let mut query = conn.prepare(
        "SELECT library, COUNT(*) FROM song WHERE state = 'downloaded'
         GROUP BY library ORDER BY library",
    )?;
    let rows = query.query_map([], |row| Ok((row.get::<_, String>(0)?, unsigned(row, 1)?)))?;
    let mut found = Vec::new();
    for row in rows {
        let (name, songs) = row?;
        found.push(LibrarySummary {
            id: LibraryId::from(name.clone()),
            name,
            songs,
        });
    }
    Ok(found)
}

/// The notices, oldest first.
fn notices(conn: &Connection) -> Result<Vec<ErrorInfo>, StoreError> {
    let mut query = conn.prepare("SELECT message, advice FROM notice ORDER BY n")?;
    let rows = query.query_map([], |row| {
        Ok(ErrorInfo {
            message: row.get(0)?,
            advice: row.get(1)?,
        })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

/// The songs of the open Review or attention list.
fn songs_open(
    conn: &Connection,
    library: &str,
    open: Option<SongsOpen>,
) -> Result<Option<SongList>, StoreError> {
    Ok(match open {
        None => None,
        Some(SongsOpen::Review(source)) => Some(SongList::Review(
            held_in(conn, library, source.as_ref())?.into(),
        )),
        Some(SongsOpen::Attention) => {
            Some(SongList::Attention(attention_in(conn, library)?.into()))
        }
    })
}

impl Store {
    /// Everything the home screen shows for `library`, in one read.
    ///
    /// # Errors
    /// SQLite refused.
    pub fn state(&self, library: &LibraryId) -> Result<State, StoreError> {
        self.with(|conn| {
            let key = String::from(library.clone());
            let session = session::read(conn)?;
            let mut lines = destinations::lines(conn, &key)?;
            for line in &mut lines {
                let seen = session
                    .players
                    .iter()
                    .find(|device| device.id() == line.destination.id.0);
                line.plugged_in = seen.is_some();
                line.free_bytes = seen
                    .filter(|device| device.not_mounted.is_none())
                    .map(|device| device.free_bytes);
            }
            let genres = genres(conn, &key)?;
            Ok(State {
                chosen: library.clone(),
                libraries: libraries(conn)?.into(),
                players: session.players.into(),
                sources: SourcesCard {
                    counts: source_counts(conn, &key)?,
                    lines: source_lines(conn, &key)?.into(),
                    in_hand: in_hand(conn, &key)?,
                    downloads_paused: session.downloads_paused,
                },
                library: LibraryCard {
                    genres,
                    in_hand: genre_in_hand(conn, &key)?,
                },
                destinations: DestinationsCard {
                    lines: lines.into(),
                    waiting_for_genre: genres.waiting,
                    sync_out_running: session.sync_out_running,
                },
                tools: session.tools,
                sources_form: session.sources_form,
                destinations_form: session.destinations_form,
                songs_open: songs_open(conn, &key, session.songs_open)?,
                eject: session.eject,
                notices: notices(conn)?,
            })
        })
    }
}
