//! The state (F11): everything the screen shows, in one read.

use std::sync::Arc;

use rusqlite::Connection;
use sdl_core::{
    DestinationId, DestinationsCard, ErrorInfo, FINISHED_MINUTES, Finished, LibraryCard,
    LibraryGenres, LibraryId, LibrarySummary, Listed, Notice, SongList, SourceCounts, SourceId,
    SourceLine, SourcesCard, State, SyncOutProgress, WantedSong,
};

use crate::destinations;
use crate::listing::kind_of_text;
use crate::review::{attention_in, held_in};
use crate::session::{self, SongsOpen, notice_kind_of_text};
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
        "SELECT source.id, source.kind, source.name, source.last_sync,
                listing.source IS NOT NULL, listing.entries, listing.expected
         FROM source LEFT JOIN listing
           ON listing.library = source.library AND listing.source = source.id
         WHERE source.library = ?1 AND source.ticked = 1 ORDER BY source.rowid",
    )?;
    let sources = query
        .query_map([library], |row| {
            let being_listed = row.get::<_, bool>(4)?;
            let listed = if being_listed {
                Some(Listed {
                    entries: maybe_unsigned(row, 5)?.unwrap_or(0),
                    of: maybe_unsigned(row, 6)?,
                })
            } else {
                None
            };
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                maybe_unsigned(row, 3)?,
                listed,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut lines = Vec::new();
    for (id, kind, name, last_sync, listed) in sources {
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
            being_listed: listed.is_some(),
            listed,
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

/// Every saved library with its name and song total, and whether its folder was found.
fn libraries(conn: &Connection, found: &[String]) -> Result<Vec<LibrarySummary>, StoreError> {
    let mut query = conn.prepare(
        "SELECT library.id, library.name,
                (SELECT COUNT(*) FROM song WHERE song.library = library.id
                                             AND song.state = 'downloaded')
         FROM library ORDER BY library.id",
    )?;
    let rows = query.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            unsigned(row, 2)?,
        ))
    })?;
    let mut summaries = Vec::new();
    for row in rows {
        let (id, name, songs) = row?;
        summaries.push(LibrarySummary {
            reachable: found.contains(&id),
            id: LibraryId::from(id),
            name,
            songs,
        });
    }
    Ok(summaries)
}

/// The songs of `kind` settled in each of the last [`FINISHED_MINUTES`] minutes before `now`,
/// oldest first; empty when none were.
fn finished(conn: &Connection, kind: &str, now: u64) -> Result<Finished, StoreError> {
    let mut counts = [0_u32; FINISHED_MINUTES];
    let mut query = conn.prepare("SELECT at FROM settled WHERE kind = ?1")?;
    let times = query.query_map([kind], |row| unsigned(row, 0))?;
    for at in times {
        let at = at?;
        let minutes_ago = usize::try_from(now.saturating_sub(at) / 60).unwrap_or(usize::MAX);
        if let Some(slot) = FINISHED_MINUTES
            .checked_sub(minutes_ago.saturating_add(1))
            .and_then(|index| counts.get_mut(index))
        {
            *slot = slot.saturating_add(1);
        }
    }
    Ok(Finished {
        per_minute: if counts.iter().any(|count| *count > 0) {
            Arc::from(counts.as_slice())
        } else {
            Arc::from([])
        },
    })
}

/// The notices, oldest first.
fn notices(conn: &Connection) -> Result<Vec<Notice>, StoreError> {
    let mut query = conn.prepare("SELECT n, kind, message, advice FROM notice ORDER BY n")?;
    let rows = query.query_map([], |row| {
        Ok(Notice {
            id: unsigned(row, 0)?,
            kind: notice_kind_of_text(&row.get::<_, String>(1)?),
            info: ErrorInfo {
                message: row.get(2)?,
                advice: row.get(3)?,
            },
        })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

/// How far the sync out that runs has got: its row, with the songs in hand read from the store.
fn sync_out(conn: &Connection) -> Result<Option<SyncOutProgress>, StoreError> {
    let Some(row) = session::sync_out_row(conn)? else {
        return Ok(None);
    };
    let mut query = conn.prepare("SELECT wanted FROM song WHERE uid = ?1")?;
    let mut in_hand = Vec::new();
    for uid in &row.in_hand {
        if let Some(text) = query
            .query_map([uid], |found| found.get::<_, String>(0))?
            .next()
        {
            in_hand.push(toml::from_str(&text?)?);
        }
    }
    Ok(Some(SyncOutProgress {
        destination: DestinationId(row.destination),
        done: row.done,
        total: row.total,
        in_hand,
    }))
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
    pub fn state(&self, library: &LibraryId, now: u64) -> Result<State, StoreError> {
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
                if let Some(device) = seen.filter(|device| device.not_mounted.is_none()) {
                    line.free_bytes = Some(device.free_bytes);
                    line.size_bytes = device.size_bytes;
                }
            }
            let genres = genres(conn, &key)?;
            Ok(State {
                chosen: library.clone(),
                libraries: libraries(conn, &session.libraries_found)?.into(),
                players: session.players.into(),
                sources: SourcesCard {
                    counts: source_counts(conn, &key)?,
                    lines: source_lines(conn, &key)?.into(),
                    in_hand: in_hand(conn, &key)?,
                    downloads_paused: session.downloads_paused,
                    finished: finished(conn, "download", now)?,
                },
                library: LibraryCard {
                    genres,
                    in_hand: genre_in_hand(conn, &key)?,
                    finished: finished(conn, "genre", now)?,
                    reading: session.running.reading_library,
                },
                destinations: DestinationsCard {
                    lines: lines.into(),
                    waiting_for_genre: genres.waiting,
                    sync_out_running: session.running.sync_out,
                    sync_out: sync_out(conn)?,
                    finished: finished(conn, "written", now)?,
                },
                tools: session.tools,
                sources_form: session.sources_form,
                destinations_form: session.destinations_form,
                songs_open: songs_open(conn, &key, session.songs_open)?,
                eject: session.eject,
                ejecting: session.running.ejecting,
                notices: notices(conn)?,
            })
        })
    }
}
