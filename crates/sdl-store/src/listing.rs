//! Listing (F14): *begin* saves the source and marks it being listed, each page is one commit,
//! *finish* saves the time.

use rusqlite::{OptionalExtension, Transaction, params};
use sdl_core::{Entry, Library, LibraryId, Page, Place, Source, SourceKind, WantedSong};
use uuid::Uuid;

use crate::claims::route_text;
use crate::sources::save_source;
use crate::sql::signed;
use crate::{Store, StoreError};

/// The text a source kind is stored as.
pub(crate) const fn kind_text(kind: SourceKind) -> &'static str {
    match kind {
        SourceKind::Liked => "liked",
        SourceKind::SpotifyPlaylist => "spotify_playlist",
        SourceKind::LinkPlaylist => "link_playlist",
        SourceKind::SingleLinks => "single_links",
        SourceKind::Player => "player",
    }
}

/// The source kind a stored text names.
pub(crate) fn kind_of_text(text: &str) -> SourceKind {
    match text {
        "liked" => SourceKind::Liked,
        "spotify_playlist" => SourceKind::SpotifyPlaylist,
        "link_playlist" => SourceKind::LinkPlaylist,
        "player" => SourceKind::Player,
        _ => SourceKind::SingleLinks,
    }
}

/// A song's place as text, relative to its library and without an extension.
pub(crate) fn place_of(song: &WantedSong) -> String {
    Place::of(&Library::at("", std::path::Path::new(""), true), song)
        .relative_stem()
        .to_string_lossy()
        .into_owned()
}

/// One source being listed. Dropping it before [`Listing::finish`] keeps every page it added,
/// drops nothing and leaves the source no longer listed.
pub struct Listing {
    store: Store,
    library: String,
    source: String,
    round: i64,
    next_position: i64,
    collected: bool,
    finished: bool,
}

impl Store {
    /// Begins listing `source` for `library`: saves the source and marks it being listed.
    ///
    /// # Errors
    /// SQLite refused.
    pub fn begin_listing(
        &self,
        library: &LibraryId,
        source: &Source,
    ) -> Result<Listing, StoreError> {
        self.begin_listing_of(library, source, None)
    }

    /// Begins listing `source` for `library`, as [`Store::begin_listing`], with the entries the
    /// source said it has when it said (F4): the state shows how far the listing has got of
    /// them.
    ///
    /// # Errors
    /// SQLite refused.
    pub fn begin_listing_of(
        &self,
        library: &LibraryId,
        source: &Source,
        expected: Option<u64>,
    ) -> Result<Listing, StoreError> {
        let library = String::from(library.clone());
        let round = self.with(|conn| {
            let tx = conn.transaction()?;
            save_source(&tx, &library, source)?;
            tx.execute(
                "UPDATE source SET list_round = list_round + 1 WHERE library = ?1 AND id = ?2",
                params![library, source.id.0],
            )?;
            tx.execute(
                "INSERT INTO listing (library, source, entries, expected) VALUES (?1, ?2, 0, ?3)
                 ON CONFLICT (library, source) DO UPDATE SET entries = 0, expected = ?3",
                params![library, source.id.0, expected.map(signed)],
            )?;
            let round = tx.query_row(
                "SELECT list_round FROM source WHERE library = ?1 AND id = ?2",
                params![library, source.id.0],
                |row| row.get::<_, i64>(0),
            )?;
            tx.commit()?;
            Ok(round)
        })?;
        Ok(Listing {
            store: self.clone(),
            library,
            source: source.id.0.clone(),
            round,
            next_position: 0,
            collected: source.kind.is_collected(),
            finished: false,
        })
    }
}

impl Listing {
    /// Adds one page: one commit.
    ///
    /// # Errors
    /// SQLite refused.
    pub fn add_page(&mut self, page: &Page) -> Result<(), StoreError> {
        let mut position = self.next_position;
        self.store.with(|conn| {
            let tx = conn.transaction()?;
            for entry in &page.entries {
                let never = tx
                    .query_row(
                        "SELECT 1 FROM never WHERE library = ?1 AND key = ?2",
                        params![self.library, entry.key()],
                        |_| Ok(()),
                    )
                    .optional()?
                    .is_some();
                if never {
                    continue;
                }
                let song_n = match entry {
                    Entry::Wanted { song, route } => {
                        let n = known_or_new_song(&tx, &self.library, song)?;
                        // Kept with the song while it is wanted; a failed song is wanted
                        // again below, so it takes the route as well.
                        let (kind, url) = route_text(route);
                        tx.execute(
                            "UPDATE song SET route_kind = ?2, route_url = ?3
                             WHERE n = ?1 AND state IN ('wanted', 'failed') AND decided = 0",
                            params![n, kind, url],
                        )?;
                        Some(n)
                    }
                    Entry::Delivered(key) => tx
                        .query_row(
                            "SELECT song FROM song_key WHERE library = ?1 AND key = ?2",
                            params![self.library, key],
                            |row| row.get::<_, i64>(0),
                        )
                        .optional()?,
                };
                if let Some(song_n) = song_n {
                    tx.execute(
                        "UPDATE song SET state = 'wanted', reason = NULL
                         WHERE n = ?1 AND state = 'failed'",
                        [song_n],
                    )?;
                    tx.execute(
                        "INSERT INTO membership (library, source, song, position, round)
                         VALUES (?1, ?2, ?3, ?4, ?5)
                         ON CONFLICT (library, source, song)
                         DO UPDATE SET position = ?4, round = ?5",
                        params![self.library, self.source, song_n, position, self.round],
                    )?;
                }
                position = position.saturating_add(1);
            }
            let entries = u64::try_from(page.entries.len())
                .unwrap_or(u64::MAX)
                .saturating_add(u64::try_from(page.unreadable).unwrap_or(u64::MAX));
            tx.execute(
                "UPDATE listing SET entries = entries + ?3 WHERE library = ?1 AND source = ?2",
                params![self.library, self.source, signed(entries)],
            )?;
            tx.commit()?;
            Ok(())
        })?;
        self.next_position = position;
        Ok(())
    }

    /// Finishes the listing and saves its time (seconds since the Unix epoch).
    ///
    /// # Errors
    /// SQLite refused.
    pub fn finish(mut self, at: u64) -> Result<(), StoreError> {
        // `finished` is set only once the commit went through: on any other path out of this
        // call the listing is dropped unfinished and its being-listed mark is cleared there.
        let committed = self.store.with(|conn| {
            let tx = conn.transaction()?;
            if !self.collected {
                drop_unlisted(&tx, &self.library, &self.source, self.round)?;
            }
            tx.execute(
                "UPDATE source SET last_sync = ?3 WHERE library = ?1 AND id = ?2",
                params![self.library, self.source, signed(at)],
            )?;
            tx.execute(
                "DELETE FROM listing WHERE library = ?1 AND source = ?2",
                params![self.library, self.source],
            )?;
            tx.commit()?;
            Ok(())
        });
        self.finished = committed.is_ok();
        committed
    }
}

/// A song whose file is gone: wanted again when a source names it, else it leaves the store.
pub(crate) fn lose_file(tx: &Transaction<'_>, song: i64) -> Result<(), StoreError> {
    let named: bool = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM membership WHERE song = ?1)",
        [song],
        |row| row.get(0),
    )?;
    if named {
        tx.execute(
            "UPDATE song SET state = 'wanted', genre = NULL, path = NULL, format = NULL,
                    size = NULL, modified = NULL
             WHERE n = ?1",
            [song],
        )?;
        Ok(())
    } else {
        remove_song(tx, song)
    }
}

/// Takes a song out of the store, with everything that hangs off it.
pub(crate) fn remove_song(tx: &Transaction<'_>, song: i64) -> Result<(), StoreError> {
    tx.execute("DELETE FROM in_hand WHERE song = ?1", [song])?;
    tx.execute("DELETE FROM song WHERE n = ?1", [song])?;
    Ok(())
}

/// Drops from `source` the songs its latest listing (`round`) did not give. One then named by no
/// source, not downloaded and not decided in Review leaves the store.
fn drop_unlisted(
    tx: &Transaction<'_>,
    library: &str,
    source: &str,
    round: i64,
) -> Result<(), StoreError> {
    let mut query = tx
        .prepare("SELECT song FROM membership WHERE library = ?1 AND source = ?2 AND round < ?3")?;
    let dropped = query
        .query_map(params![library, source, round], |row| row.get::<_, i64>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    tx.execute(
        "DELETE FROM membership WHERE library = ?1 AND source = ?2 AND round < ?3",
        params![library, source, round],
    )?;
    for song in dropped {
        let needed: bool = tx.query_row(
            "SELECT state = 'downloaded' OR decided = 1
                    OR EXISTS (SELECT 1 FROM membership WHERE song = song.n)
             FROM song WHERE n = ?1",
            [song],
            |row| row.get(0),
        )?;
        if !needed {
            remove_song(tx, song)?;
        }
    }
    Ok(())
}

/// The row of the song known by `song`'s key, else the one at its place (which then is known
/// by this key too), else a new one.
pub(crate) fn known_or_new_song(
    tx: &Transaction<'_>,
    library: &str,
    song: &WantedSong,
) -> Result<i64, StoreError> {
    let known = tx
        .query_row(
            "SELECT song FROM song_key WHERE library = ?1 AND key = ?2",
            params![library, song.key()],
            |row| row.get::<_, i64>(0),
        )
        .optional()?;
    if let Some(n) = known {
        return Ok(n);
    }
    let place = place_of(song).to_lowercase();
    let same_place = tx
        .query_row(
            "SELECT n FROM song WHERE library = ?1 AND place_key = ?2",
            params![library, place],
            |row| row.get::<_, i64>(0),
        )
        .optional()?;
    match same_place {
        Some(n) => {
            tx.execute(
                "INSERT INTO song_key (library, key, song) VALUES (?1, ?2, ?3)",
                params![library, song.key(), n],
            )?;
            Ok(n)
        }
        None => new_song(tx, library, song),
    }
}

/// A new wanted row for `song`, known by its key. Returns its row number.
fn new_song(tx: &Transaction<'_>, library: &str, song: &WantedSong) -> Result<i64, StoreError> {
    let place = place_of(song);
    tx.execute(
        "INSERT INTO song (uid, library, place, place_key, wanted, state)
         VALUES (?1, ?2, ?3, ?4, ?5, 'wanted')",
        params![
            Uuid::new_v4().to_string(),
            library,
            place,
            place.to_lowercase(),
            toml::to_string(song)?
        ],
    )?;
    let n = tx.last_insert_rowid();
    tx.execute(
        "INSERT INTO song_key (library, key, song) VALUES (?1, ?2, ?3)",
        params![library, song.key(), n],
    )?;
    Ok(n)
}

impl Drop for Listing {
    fn drop(&mut self) {
        if self.finished {
            return;
        }
        // Nothing can be done about a failure here: the listing flag is session state and goes
        // when the app closes.
        let _ = self.store.with(|conn| {
            conn.execute(
                "DELETE FROM listing WHERE library = ?1 AND source = ?2",
                params![self.library, self.source],
            )?;
            Ok(())
        });
    }
}
