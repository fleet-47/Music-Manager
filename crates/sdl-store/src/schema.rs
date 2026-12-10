//! The schema, its versions, and the settings every connection is opened with (F14).

use rusqlite::Connection;
use rusqlite_migration::{M, Migrations};

use crate::StoreError;

/// What outlasts the app. A song is one row per library and place; the keys it is known by, the
/// sources that name it and what a destination holds hang off it.
const DURABLE: &str = "
CREATE TABLE setting (key TEXT PRIMARY KEY, value TEXT NOT NULL);

CREATE TABLE library (id TEXT PRIMARY KEY, name TEXT NOT NULL);

CREATE TABLE source (
    library TEXT NOT NULL,
    id TEXT NOT NULL,
    kind TEXT NOT NULL,
    name TEXT NOT NULL,
    ticked INTEGER NOT NULL DEFAULT 1,
    file_name TEXT,
    address TEXT,
    last_sync INTEGER,
    list_round INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (library, id)
);

CREATE TABLE song (
    n INTEGER PRIMARY KEY AUTOINCREMENT,
    uid TEXT NOT NULL UNIQUE,
    library TEXT NOT NULL,
    place TEXT NOT NULL,
    place_key TEXT NOT NULL,
    wanted TEXT NOT NULL,
    state TEXT NOT NULL,
    genre TEXT,
    reason TEXT,
    candidates TEXT,
    route_kind TEXT,
    route_url TEXT,
    decided INTEGER NOT NULL DEFAULT 0,
    path TEXT,
    format TEXT,
    size INTEGER,
    modified INTEGER,
    UNIQUE (library, place_key)
);

CREATE TABLE song_key (
    library TEXT NOT NULL,
    key TEXT NOT NULL,
    song INTEGER NOT NULL REFERENCES song (n) ON DELETE CASCADE,
    PRIMARY KEY (library, key)
);

CREATE TABLE membership (
    library TEXT NOT NULL,
    source TEXT NOT NULL,
    song INTEGER NOT NULL REFERENCES song (n) ON DELETE CASCADE,
    position INTEGER NOT NULL,
    round INTEGER NOT NULL,
    PRIMARY KEY (library, source, song)
);

CREATE TABLE never (
    library TEXT NOT NULL,
    key TEXT NOT NULL,
    PRIMARY KEY (library, key)
);

CREATE TABLE destination (
    id TEXT PRIMARY KEY,
    kind TEXT NOT NULL,
    name TEXT NOT NULL,
    choice TEXT NOT NULL,
    library TEXT,
    free_bytes INTEGER,
    size_bytes INTEGER,
    last_sync INTEGER,
    last_scan INTEGER
);

CREATE TABLE destination_song (
    destination TEXT NOT NULL REFERENCES destination (id) ON DELETE CASCADE,
    song INTEGER NOT NULL REFERENCES song (n) ON DELETE CASCADE,
    PRIMARY KEY (destination, song)
);
";

/// What belongs to one run of the app: temporary tables of the same connection, gone when it
/// closes and never written to the file.
const SESSION: &str = "
CREATE TEMP TABLE in_hand (song INTEGER PRIMARY KEY, stage TEXT NOT NULL);
CREATE TEMP TABLE listing (library TEXT NOT NULL, source TEXT NOT NULL, entries INTEGER NOT NULL DEFAULT 0, expected INTEGER, PRIMARY KEY (library, source));
CREATE TEMP TABLE session (key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TEMP TABLE settled (kind TEXT NOT NULL, subject TEXT NOT NULL, at INTEGER NOT NULL);
CREATE TEMP TABLE notice (n INTEGER PRIMARY KEY AUTOINCREMENT, kind TEXT NOT NULL DEFAULT 'problem', message TEXT NOT NULL, advice TEXT NOT NULL);
";

/// Opens the connection the F14 way, brings the file's schema up to date and makes the session
/// tables.
pub(crate) fn prepare(conn: &mut Connection) -> Result<(), StoreError> {
    conn.pragma_update_and_check(None, "journal_mode", "WAL", |row| row.get::<_, String>(0))?;
    conn.pragma_update(None, "synchronous", "FULL")?;
    conn.pragma_update(None, "fullfsync", "ON")?;
    conn.pragma_update(None, "checkpoint_fullfsync", "ON")?;
    conn.pragma_update(None, "foreign_keys", "ON")?;
    Migrations::new(vec![M::up(DURABLE)]).to_latest(conn)?;
    conn.execute_batch(SESSION)?;
    Ok(())
}
