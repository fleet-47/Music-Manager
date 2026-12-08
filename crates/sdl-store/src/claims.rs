//! Claiming songs for a stage, releasing a claim, and settling an outcome (F14).

use std::path::PathBuf;

use rusqlite::types::Value;
use rusqlite::{Row, Transaction, params};
use sdl_core::{
    Claimed, DownloadOutcome, GenreOutcome, LibraryId, Route, SongId, Stage, WantedSong,
};

use crate::listing::lose_file;
use crate::review::CandidateRow;
use crate::sql::{limit, signed};
use crate::{Store, StoreError};

/// The text a stage is kept as while it holds a song.
const fn stage_text(stage: Stage) -> &'static str {
    match stage {
        Stage::Download => "download",
        Stage::Genre => "genre",
    }
}

/// The route a stored song carries: the search, unless Review decided another.
fn route_of(kind: Option<&str>, url: Option<String>) -> Route {
    match (kind, url) {
        (Some("link"), Some(url)) => Route::Link { url },
        (Some("audio"), Some(url)) => Route::LinkAudio { url },
        (Some("file"), Some(path)) => Route::File { path: path.into() },
        _ => Route::Search,
    }
}

/// Notes for this run that `subject` finished a piece of work of `kind` at `at`.
pub(crate) fn note_settled(
    tx: &Transaction<'_>,
    kind: &str,
    subject: &str,
    at: u64,
) -> Result<(), StoreError> {
    tx.execute(
        "INSERT INTO settled (kind, subject, at) VALUES (?1, ?2, ?3)",
        params![kind, subject, signed(at)],
    )?;
    Ok(())
}

/// The route as it is stored: its kind and its address or path; the search is stored as none.
pub(crate) fn route_text(route: &Route) -> (Option<&'static str>, Option<String>) {
    match route {
        Route::Search => (None, None),
        Route::Link { url } => (Some("link"), Some(url.clone())),
        Route::LinkAudio { url } => (Some("audio"), Some(url.clone())),
        Route::File { path } => (Some("file"), Some(path.to_string_lossy().into_owned())),
    }
}

/// A claimed row: its number, song ID, library, wanted song, route and file.
type ClaimedRow = (i64, String, String, String, Route, Option<String>);

/// A claimed song from a row of `n, uid, library, wanted, route_kind, route_url, path`.
fn claimed_of(row: &Row<'_>) -> rusqlite::Result<ClaimedRow> {
    let kind: Option<String> = row.get(4)?;
    Ok((
        row.get(0)?,
        row.get(1)?,
        row.get(2)?,
        row.get(3)?,
        route_of(kind.as_deref(), row.get(5)?),
        row.get(6)?,
    ))
}

/// A song the genre stage has claimed, and its file in the library.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GenreClaim {
    /// The claimed song.
    pub claimed: Claimed,
    /// Its file.
    pub file: PathBuf,
}

impl Store {
    /// Gives `stage` up to `how_many` songs and holds them until they are settled or released.
    /// The download stage gets the oldest *wanted* songs named by a ticked source or decided in
    /// Review, with their routes.
    ///
    /// # Errors
    /// SQLite refused.
    pub fn claim(&self, stage: Stage, how_many: usize) -> Result<Vec<Claimed>, StoreError> {
        Ok(self
            .claim_with_files(stage, how_many)?
            .into_iter()
            .map(|(claimed, _)| claimed)
            .collect())
    }

    /// The genre stage's claim: up to `how_many` *downloaded* songs waiting for a genre, oldest
    /// first, each with its file, held until settled or released.
    ///
    /// # Errors
    /// SQLite refused.
    pub fn claim_genres(&self, how_many: usize) -> Result<Vec<GenreClaim>, StoreError> {
        Ok(self
            .claim_with_files(Stage::Genre, how_many)?
            .into_iter()
            .filter_map(|(claimed, file)| file.map(|file| GenreClaim { claimed, file }))
            .collect())
    }

    /// Claims for `stage`, each song with its file when it has one.
    fn claim_with_files(
        &self,
        stage: Stage,
        how_many: usize,
    ) -> Result<Vec<(Claimed, Option<PathBuf>)>, StoreError> {
        let wanted = match stage {
            Stage::Download => {
                "state = 'wanted' AND (decided = 1 OR EXISTS (
                    SELECT 1 FROM membership JOIN source
                      ON source.library = membership.library AND source.id = membership.source
                    WHERE membership.song = song.n AND source.ticked = 1))"
            }
            Stage::Genre => "state = 'downloaded' AND genre = 'waiting' AND path IS NOT NULL",
        };
        self.with(|conn| {
            let tx = conn.transaction()?;
            let found = crate::session::read(&tx)?.libraries_found;
            let places = found.iter().map(|_| "?").collect::<Vec<_>>().join(", ");
            let rows = {
                let mut query = tx.prepare(&format!(
                    "SELECT n, uid, library, wanted, route_kind, route_url, path FROM song
                     WHERE {wanted} AND library IN ({places})
                       AND n NOT IN (SELECT song FROM in_hand)
                     ORDER BY n LIMIT ?"
                ))?;
                let mut values: Vec<Value> = found.into_iter().map(Value::Text).collect();
                values.push(Value::Integer(limit(how_many)));
                query
                    .query_map(rusqlite::params_from_iter(values), claimed_of)?
                    .collect::<Result<Vec<_>, _>>()?
            };
            let mut claimed = Vec::new();
            for (n, uid, library, wanted, route, path) in rows {
                tx.execute(
                    "INSERT INTO in_hand (song, stage) VALUES (?1, ?2)",
                    params![n, stage_text(stage)],
                )?;
                claimed.push((
                    Claimed {
                        id: SongId(uid),
                        library: LibraryId::from(library),
                        song: toml::from_str::<WantedSong>(&wanted)?,
                        route,
                    },
                    path.map(PathBuf::from),
                ));
            }
            tx.commit()?;
            Ok(claimed)
        })
    }

    /// Undoes a claim: the song can be claimed again.
    ///
    /// # Errors
    /// SQLite refused.
    pub fn release(&self, song: &SongId) -> Result<(), StoreError> {
        self.with(|conn| {
            conn.execute(
                "DELETE FROM in_hand WHERE song IN (SELECT n FROM song WHERE uid = ?1)",
                [&song.0],
            )?;
            Ok(())
        })
    }

    /// Settles a download: one commit. A landed song is *downloaded* with its genre *waiting*.
    ///
    /// # Errors
    /// SQLite refused.
    pub fn settle_download(
        &self,
        song: &SongId,
        outcome: &DownloadOutcome,
        at: u64,
    ) -> Result<(), StoreError> {
        self.with(|conn| {
            let tx = conn.transaction()?;
            match outcome {
                DownloadOutcome::Landed { path, format, .. } => {
                    note_settled(&tx, "download", &song.0, at)?;
                    tx.execute(
                        "UPDATE song SET state = 'downloaded', genre = 'waiting', path = ?2,
                                format = ?3, reason = NULL, candidates = NULL,
                                route_kind = NULL, route_url = NULL, decided = 0
                         WHERE uid = ?1",
                        params![song.0, path.to_string_lossy(), format.extension()],
                    )?;
                }
                DownloadOutcome::Held { candidates, reason } => {
                    let candidates = toml::to_string(&CandidateRow {
                        candidates: candidates.clone(),
                    })?;
                    tx.execute(
                        "UPDATE song SET state = 'held', reason = ?2, candidates = ?3
                         WHERE uid = ?1",
                        params![song.0, reason, candidates],
                    )?;
                }
                DownloadOutcome::Failed { reason } => {
                    tx.execute(
                        "UPDATE song SET state = 'failed', reason = ?2, candidates = NULL
                         WHERE uid = ?1",
                        params![song.0, reason],
                    )?;
                }
            }
            tx.execute(
                "DELETE FROM in_hand WHERE song IN (SELECT n FROM song WHERE uid = ?1)",
                [&song.0],
            )?;
            tx.commit()?;
            Ok(())
        })
    }

    /// Settles a genre job: one commit. *Found* gives the song its genre, *none found* records
    /// that none was found.
    ///
    /// # Errors
    /// SQLite refused.
    pub fn settle_genre(
        &self,
        song: &SongId,
        outcome: GenreOutcome,
        at: u64,
    ) -> Result<(), StoreError> {
        let genre = match outcome {
            GenreOutcome::Found => Some("has"),
            GenreOutcome::NoneFound => Some("none"),
            GenreOutcome::FileGone | GenreOutcome::TryLater => None,
        };
        self.with(|conn| {
            let tx = conn.transaction()?;
            if outcome == GenreOutcome::FileGone {
                let n = tx.query_row("SELECT n FROM song WHERE uid = ?1", [&song.0], |row| {
                    row.get::<_, i64>(0)
                })?;
                lose_file(&tx, n)?;
            }
            if outcome == GenreOutcome::Found {
                note_settled(&tx, "genre", &song.0, at)?;
            }
            if let Some(genre) = genre {
                tx.execute(
                    "UPDATE song SET genre = ?2 WHERE uid = ?1",
                    params![song.0, genre],
                )?;
            }
            tx.execute(
                "DELETE FROM in_hand WHERE song IN (SELECT n FROM song WHERE uid = ?1)",
                [&song.0],
            )?;
            tx.commit()?;
            Ok(())
        })
    }

    /// Makes every *none found* song of `library` wait for its genre again.
    ///
    /// # Errors
    /// SQLite refused.
    pub fn ask_for_genres_again(&self, library: &LibraryId) -> Result<(), StoreError> {
        let library = String::from(library.clone());
        self.with(|conn| {
            conn.execute(
                "UPDATE song SET genre = 'waiting'
                 WHERE library = ?1 AND state = 'downloaded' AND genre = 'none'",
                [&library],
            )?;
            Ok(())
        })
    }
}
