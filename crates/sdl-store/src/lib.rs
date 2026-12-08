//! The store (F14): one SQLite file whose interface is what happens to a song.
//!
//! Tables and every rule about a song's state are private. One connection sits behind a lock;
//! the runner is the only caller.

mod claims;
mod destinations;
mod error;
mod import;
mod listing;
mod reconcile;
mod review;
mod schema;
mod selection;
mod session;
mod settings;
mod sources;
mod sql;
mod state;

#[cfg(test)]
mod tests;

use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use rusqlite::Connection;

pub use claims::GenreClaim;
pub use destinations::{DiskSpace, Holds};
pub use error::StoreError;
pub use listing::Listing;
pub use reconcile::{FileTags, KnownFile, SeenFile};
pub use selection::{SelectedSong, SongSelection};
pub use session::{Session, SongsOpen};
pub use sources::{PlaylistSong, PlaylistSongs, SourceInfo};

/// The store. Cloning it shares the one connection.
#[derive(Clone)]
pub struct Store {
    conn: Arc<Mutex<Connection>>,
}

impl Store {
    /// A store held in memory, for tests.
    ///
    /// # Errors
    /// SQLite could not be opened or the schema could not be made.
    pub fn open_in_memory() -> Result<Self, StoreError> {
        Self::from_connection(Connection::open_in_memory()?)
    }

    /// A store in the file at `path`, made when it is not there. It is opened with the settings
    /// F14 names.
    ///
    /// # Errors
    /// The file could not be opened or its schema could not be brought up to date.
    pub fn open(path: &Path) -> Result<Self, StoreError> {
        Self::from_connection(Connection::open(path)?)
    }

    fn from_connection(mut conn: Connection) -> Result<Self, StoreError> {
        schema::prepare(&mut conn)?;
        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
        })
    }

    /// Runs `work` on the one connection.
    pub(crate) fn with<R>(
        &self,
        work: impl FnOnce(&mut Connection) -> Result<R, StoreError>,
    ) -> Result<R, StoreError> {
        let mut conn = self.conn.lock().unwrap_or_else(PoisonError::into_inner);
        work(&mut conn)
    }
}
