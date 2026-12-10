//! Held songs and what is decided about them (F8, F14).

use rusqlite::{Connection, OptionalExtension, params};
use sdl_core::{
    Attention, AttentionKind, Candidate, HeldSong, LibraryId, ReviewChoice, SongId, SongSource,
    Source, SourceId, WantedSong,
};
use serde::{Deserialize, Serialize};

use crate::listing::{kind_of_text, remove_song};
use crate::{Store, StoreError};

/// Candidates as they are stored: TOML has no top-level list.
#[derive(Serialize, Deserialize)]
pub(crate) struct CandidateRow {
    pub(crate) candidates: Vec<Candidate>,
}

/// A library's (its text) held songs with their candidates, reasons and the sources that name
/// them, oldest first; only those of `source` when it is given.
pub(crate) fn held_in(
    conn: &Connection,
    library: &str,
    source: Option<&SourceId>,
) -> Result<Vec<HeldSong>, StoreError> {
    let mut query = conn.prepare(
        "SELECT n, uid, wanted, candidates, reason FROM song
         WHERE library = ?1 AND state = 'held'
           AND (?2 IS NULL OR EXISTS (SELECT 1 FROM membership
                WHERE membership.song = song.n AND membership.library = song.library
                  AND membership.source = ?2))
         ORDER BY n",
    )?;
    let rows = query
        .query_map(params![library, source.map(|id| id.0.as_str())], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, Option<String>>(3)?,
                row.get::<_, Option<String>>(4)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut named_by = conn.prepare(
        "SELECT source.id, source.kind, source.name, source.address FROM membership JOIN source
           ON source.library = membership.library AND source.id = membership.source
         WHERE membership.song = ?1 ORDER BY source.rowid",
    )?;
    let mut held = Vec::new();
    for (n, uid, wanted, candidates, reason) in rows {
        let sources = named_by
            .query_map([n], |row| {
                Ok(Source {
                    id: SourceId(row.get(0)?),
                    kind: kind_of_text(&row.get::<_, String>(1)?),
                    name: row.get(2)?,
                    address: row.get(3)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        held.push(HeldSong {
            id: SongId(uid),
            song: toml::from_str::<WantedSong>(&wanted)?,
            sources,
            candidates: match candidates {
                Some(text) => toml::from_str::<CandidateRow>(&text)?.candidates,
                None => Vec::new(),
            },
            reason: reason.unwrap_or_default(),
        });
    }
    Ok(held)
}

/// A library's (its text) held and failed songs with their reasons, oldest first.
pub(crate) fn attention_in(conn: &Connection, library: &str) -> Result<Vec<Attention>, StoreError> {
    let mut query = conn.prepare(
        "SELECT state, wanted, reason FROM song
         WHERE library = ?1 AND state IN ('held', 'failed') ORDER BY n",
    )?;
    let rows = query
        .query_map([library], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<String>>(2)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut items = Vec::new();
    for (state, wanted, reason) in rows {
        let song = toml::from_str::<WantedSong>(&wanted)?;
        items.push(Attention {
            kind: if state == "held" {
                AttentionKind::Held
            } else {
                AttentionKind::Failed
            },
            artist: song.artists_joined(),
            title: song.title,
            reason: reason.unwrap_or_default(),
        });
    }
    Ok(items)
}

impl Store {
    /// A library's held songs with their candidates, reasons and the sources that name them,
    /// oldest first; only those of `source` when it is given.
    ///
    /// # Errors
    /// SQLite refused.
    pub fn held(
        &self,
        library: &LibraryId,
        source: Option<&SourceId>,
    ) -> Result<Vec<HeldSong>, StoreError> {
        let library = String::from(library.clone());
        self.with(|conn| held_in(conn, &library, source))
    }

    /// Makes every held song of `library` *wanted* again, with the route it had, so the download
    /// stage searches for it once more (F3).
    ///
    /// # Errors
    /// SQLite refused.
    pub fn try_held_again(&self, library: &LibraryId) -> Result<(), StoreError> {
        let library = String::from(library.clone());
        self.with(|conn| {
            conn.execute(
                "UPDATE song SET state = 'wanted', reason = NULL, candidates = NULL
                 WHERE library = ?1 AND state = 'held'",
                [&library],
            )?;
            Ok(())
        })
    }

    /// A library's held and failed songs with their reasons, oldest first.
    ///
    /// # Errors
    /// SQLite refused.
    pub fn attention(&self, library: &LibraryId) -> Result<Vec<Attention>, StoreError> {
        let library = String::from(library.clone());
        self.with(|conn| attention_in(conn, &library))
    }

    /// Applies the owner's choice for a held song: a candidate, the link's own audio or a pasted
    /// link makes it *wanted* with that route; later changes nothing; never removes it.
    ///
    /// # Errors
    /// SQLite refused, or the link's own audio was chosen for a song that did not come from a
    /// link.
    pub fn decide(&self, song: &SongId, choice: &ReviewChoice) -> Result<(), StoreError> {
        if *choice == ReviewChoice::Never {
            return self.never(song);
        }
        let route = match choice {
            ReviewChoice::Candidate(candidate) => Some(("link", candidate.url())),
            ReviewChoice::PastedLink(url) => Some(("link", url.clone())),
            ReviewChoice::OwnAudio => Some(("audio", self.item_url(song)?)),
            ReviewChoice::Later | ReviewChoice::Never => None,
        };
        let Some((kind, url)) = route else {
            return Ok(());
        };
        self.with(|conn| {
            conn.execute(
                "UPDATE song SET state = 'wanted', route_kind = ?2, route_url = ?3, decided = 1,
                        reason = NULL, candidates = NULL
                 WHERE uid = ?1 AND state = 'held'",
                params![song.0, kind, url],
            )?;
            Ok(())
        })
    }

    /// Removes the song and remembers every key it is known by as never, for its library.
    fn never(&self, song: &SongId) -> Result<(), StoreError> {
        self.with(|conn| {
            let tx = conn.transaction()?;
            let Some(n) = tx
                .query_row(
                    "SELECT n FROM song WHERE uid = ?1 AND state = 'held'",
                    [&song.0],
                    |row| row.get::<_, i64>(0),
                )
                .optional()?
            else {
                return Ok(());
            };
            tx.execute(
                "INSERT OR IGNORE INTO never (library, key)
                 SELECT library, key FROM song_key WHERE song = ?1",
                [n],
            )?;
            remove_song(&tx, n)?;
            tx.commit()?;
            Ok(())
        })
    }

    /// The address of the item a link song came from.
    fn item_url(&self, song: &SongId) -> Result<String, StoreError> {
        let wanted = self.with(|conn| {
            Ok(
                conn.query_row("SELECT wanted FROM song WHERE uid = ?1", [&song.0], |row| {
                    row.get::<_, String>(0)
                })?,
            )
        })?;
        match toml::from_str::<WantedSong>(&wanted)?.source {
            SongSource::Link { item_url, .. } => Ok(item_url),
            SongSource::Spotify { .. } | SongSource::File { .. } => Err(StoreError::NotFromALink),
        }
    }
}
