//! The one-time import of the old settings files (F14): `state.toml`, `review.toml` and
//! `pending_enrichment.toml`, read through the store's own calls and then renamed.

use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use rusqlite::{Transaction, params};
use sdl_core::{
    Candidate, Destination, DestinationChoice, Format, LIKED_SONGS_ID, LIKED_SONGS_NAME, LibraryId,
    Quality, Route, Selection, SongSource, Source, SourceId, SourceKind, WantedSong,
};
use serde::Deserialize;
use serde::de::DeserializeOwned;

use crate::claims::route_text;
use crate::listing::known_or_new_song;
use crate::review::CandidateRow;
use crate::{Store, StoreError};

#[derive(Deserialize)]
#[serde(untagged)]
enum OldNever {
    Key(String),
    Entry {
        key: String,
        #[serde(default)]
        library: LibraryId,
    },
}

#[derive(Deserialize)]
struct OldDevice {
    #[serde(default)]
    name: String,
    #[serde(default)]
    last_synced: Option<LibraryId>,
    #[serde(default)]
    what: Selection,
    #[serde(default)]
    format: Option<Format>,
    #[serde(default)]
    quality: Quality,
    #[serde(default = "yes")]
    keep_cover: bool,
}

#[derive(Deserialize)]
struct OldConvert {
    #[serde(default)]
    library: LibraryId,
    #[serde(default)]
    what: Selection,
    #[serde(default = "mp3")]
    format: Format,
    #[serde(default)]
    quality: Quality,
    #[serde(default = "yes")]
    keep_cover: bool,
    #[serde(default = "converted")]
    destination: PathBuf,
}

#[derive(Deserialize)]
struct OldState {
    #[serde(default)]
    ticked_lists: Vec<String>,
    #[serde(default)]
    convert: Option<OldConvert>,
    #[serde(default)]
    devices: BTreeMap<String, OldDevice>,
    #[serde(default)]
    never: Vec<OldNever>,
}

#[derive(Deserialize)]
struct OldHeld {
    #[serde(default)]
    library: LibraryId,
    /// A `WantedSong` as the old file wrote it, which may carry a `direct` flag the new song
    /// no longer has.
    song: toml::Value,
    #[serde(default)]
    from: Vec<String>,
    #[serde(default)]
    from_files: Vec<String>,
    #[serde(default)]
    candidates: Vec<Candidate>,
    reason: String,
}

#[derive(Deserialize)]
struct OldReview {
    #[serde(default)]
    held: Vec<OldHeld>,
}

#[derive(Deserialize)]
struct OldPending {
    #[serde(default)]
    library: LibraryId,
    #[serde(default)]
    asked: bool,
    song: WantedSong,
}

#[derive(Deserialize)]
struct OldQueue {
    #[serde(default)]
    pending: Vec<OldPending>,
}

const fn yes() -> bool {
    true
}

const fn mp3() -> Format {
    Format::Mp3
}

fn converted() -> PathBuf {
    PathBuf::from("~/Music-converted")
}

/// `path` with a leading `~` made the home folder.
fn expand_home(path: &Path) -> PathBuf {
    match (path.strip_prefix("~"), std::env::home_dir()) {
        (Ok(rest), Some(home)) => home.join(rest),
        _ => path.to_path_buf(),
    }
}

fn file_error(path: &Path, message: &impl ToString) -> StoreError {
    StoreError::File {
        path: path.to_string_lossy().into_owned(),
        message: message.to_string(),
    }
}

/// The file at `path` read as `T`; `None` when there is no such file.
fn read<T: DeserializeOwned>(path: &Path) -> Result<Option<T>, StoreError> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(file_error(path, &error)),
    };
    toml::from_str(&text)
        .map(Some)
        .map_err(|error| file_error(path, &error))
}

/// Renames `path` to `<name>.imported`.
fn mark_imported(path: &Path) -> Result<(), StoreError> {
    let mut renamed = path.as_os_str().to_owned();
    renamed.push(".imported");
    std::fs::rename(path, renamed).map_err(|error| file_error(path, &error))
}

impl Store {
    /// Reads the old settings files found in `folder` into the store and renames each one
    /// `<name>.imported`. A file that cannot be read stops the import and nothing is renamed.
    ///
    /// # Errors
    /// A file could not be read, understood or renamed, or SQLite refused.
    pub fn import_old_files(&self, folder: &Path) -> Result<(), StoreError> {
        let state_path = folder.join("state.toml");
        let review_path = folder.join("review.toml");
        let queue_path = folder.join("pending_enrichment.toml");
        let state = read::<OldState>(&state_path)?;
        let review = read::<OldReview>(&review_path)?;
        let queue = read::<OldQueue>(&queue_path)?;
        self.save_met_libraries(state.as_ref(), review.as_ref(), queue.as_ref())?;
        if let Some(state) = &state {
            self.import_state(state)?;
        }
        if let Some(review) = &review {
            self.import_review(review)?;
        }
        if let Some(queue) = &queue {
            self.import_queue(queue)?;
        }
        for (path, found) in [
            (&state_path, state.is_some()),
            (&review_path, review.is_some()),
            (&queue_path, queue.is_some()),
        ] {
            if found {
                mark_imported(path)?;
            }
        }
        Ok(())
    }

    /// Saves each library other than the owner's that the old files name, by its name; the
    /// owner's is saved at start.
    fn save_met_libraries(
        &self,
        state: Option<&OldState>,
        review: Option<&OldReview>,
        queue: Option<&OldQueue>,
    ) -> Result<(), StoreError> {
        let mut met: Vec<&LibraryId> = Vec::new();
        if let Some(state) = state {
            met.extend(
                state
                    .devices
                    .values()
                    .filter_map(|device| device.last_synced.as_ref()),
            );
            met.extend(state.convert.iter().map(|convert| &convert.library));
            met.extend(state.never.iter().filter_map(|never| match never {
                OldNever::Entry { library, .. } => Some(library),
                OldNever::Key(_) => None,
            }));
        }
        met.extend(
            review
                .iter()
                .flat_map(|review| review.held.iter().map(|held| &held.library)),
        );
        met.extend(
            queue
                .iter()
                .flat_map(|queue| queue.pending.iter().map(|song| &song.library)),
        );
        self.with(|conn| {
            for library in met {
                if let LibraryId::Other(name) = library {
                    conn.execute(
                        "INSERT OR IGNORE INTO library (id, name) VALUES (?1, ?1)",
                        [name],
                    )?;
                }
            }
            Ok(())
        })
    }

    fn import_state(&self, state: &OldState) -> Result<(), StoreError> {
        let ticked: Vec<Source> = state
            .ticked_lists
            .iter()
            .map(|id| {
                if id == LIKED_SONGS_ID {
                    Source {
                        id: SourceId(id.clone()),
                        kind: SourceKind::Liked,
                        name: LIKED_SONGS_NAME.to_owned(),
                        address: None,
                    }
                } else {
                    Source {
                        id: SourceId(id.clone()),
                        kind: SourceKind::SpotifyPlaylist,
                        name: id.clone(),
                        address: None,
                    }
                }
            })
            .collect();
        self.set_ticks(&LibraryId::Own, &ticked)?;
        for never in &state.never {
            let (library, key) = match never {
                OldNever::Key(key) => (LibraryId::Own, key),
                OldNever::Entry { key, library } => (library.clone(), key),
            };
            self.mark_never(&library, key)?;
        }
        for (id, device) in &state.devices {
            let destination = Destination {
                id: sdl_core::DestinationId(id.clone()),
                kind: sdl_core::DestinationKind::Player,
                name: if device.name.is_empty() {
                    id.clone()
                } else {
                    device.name.clone()
                },
            };
            let choice = DestinationChoice {
                what: device.what.clone(),
                format: device.format,
                quality: device.quality,
                keep_cover: device.keep_cover,
            };
            self.remember_destination(&destination, &choice, device.last_synced.as_ref(), None)?;
        }
        if let Some(convert) = &state.convert {
            let destination = Destination::folder(&expand_home(&convert.destination));
            let choice = DestinationChoice {
                what: convert.what.clone(),
                format: Some(if convert.format == Format::Opus {
                    Format::Mp3
                } else {
                    convert.format
                }),
                quality: convert.quality,
                keep_cover: convert.keep_cover,
            };
            self.remember_destination(&destination, &choice, Some(&convert.library), None)?;
        }
        Ok(())
    }

    fn mark_never(&self, library: &LibraryId, key: &str) -> Result<(), StoreError> {
        let library = String::from(library.clone());
        self.with(|conn| {
            conn.execute(
                "INSERT OR IGNORE INTO never (library, key) VALUES (?1, ?2)",
                rusqlite::params![library, key],
            )?;
            Ok(())
        })
    }

    fn import_review(&self, review: &OldReview) -> Result<(), StoreError> {
        self.with(|conn| {
            let tx = conn.transaction()?;
            for held in &review.held {
                let library = String::from(held.library.clone());
                let song: WantedSong =
                    held.song
                        .clone()
                        .try_into()
                        .map_err(|error| StoreError::File {
                            path: "review.toml".to_owned(),
                            message: format!("{error}"),
                        })?;
                let n = known_or_new_song(&tx, &library, &song)?;
                // Only an old direct `music.youtube.com` item carried a route of its own: its
                // address. Every other held song keeps the search.
                let direct = held
                    .song
                    .get("source")
                    .and_then(|source| source.get("direct"))
                    .and_then(toml::Value::as_bool)
                    .unwrap_or(false);
                let route = match (&song.source, direct) {
                    (SongSource::Link { item_url, .. }, true) => route_text(&Route::Link {
                        url: item_url.clone(),
                    }),
                    _ => route_text(&Route::Search),
                };
                tx.execute(
                    "UPDATE song SET state = 'held', reason = ?2, candidates = ?3,
                            route_kind = ?4, route_url = ?5 WHERE n = ?1",
                    params![
                        n,
                        held.reason,
                        toml::to_string(&CandidateRow {
                            candidates: held.candidates.clone()
                        })?,
                        route.0,
                        route.1
                    ],
                )?;
                for source in held_sources(&tx, &library, held)? {
                    tx.execute(
                        "INSERT INTO membership (library, source, song, position, round)
                         SELECT ?1, ?2, ?3,
                                COALESCE((SELECT MAX(position) + 1 FROM membership
                                          WHERE library = ?1 AND source = ?2), 0),
                                list_round
                         FROM source WHERE library = ?1 AND id = ?2
                         ON CONFLICT (library, source, song) DO NOTHING",
                        params![library, source, n],
                    )?;
                }
            }
            tx.commit()?;
            Ok(())
        })
    }

    fn import_queue(&self, queue: &OldQueue) -> Result<(), StoreError> {
        self.with(|conn| {
            let tx = conn.transaction()?;
            for pending in &queue.pending {
                let library = String::from(pending.library.clone());
                let n = known_or_new_song(&tx, &library, &pending.song)?;
                if pending.asked {
                    tx.execute("UPDATE song SET genre = 'none' WHERE n = ?1", [n])?;
                }
            }
            tx.commit()?;
            Ok(())
        })
    }
}

/// The sources of `library` a held song's old file names, by playlist name or file name.
fn held_sources(
    tx: &Transaction<'_>,
    library: &str,
    held: &OldHeld,
) -> Result<Vec<String>, StoreError> {
    let mut found: Vec<String> = Vec::new();
    for (column, names) in [("name", &held.from), ("file_name", &held.from_files)] {
        for name in names {
            let mut query = tx.prepare(&format!(
                "SELECT id FROM source WHERE library = ?1 AND lower({column}) = lower(?2)"
            ))?;
            let ids = query
                .query_map(params![library, name], |row| row.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?;
            for id in ids {
                if !found.contains(&id) {
                    found.push(id);
                }
            }
        }
    }
    Ok(found)
}
