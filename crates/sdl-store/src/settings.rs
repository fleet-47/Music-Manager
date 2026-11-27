//! What the store remembers about the app itself: the chosen library (F12).

use rusqlite::{OptionalExtension, params};
use sdl_core::LibraryId;

use crate::{Store, StoreError};

impl Store {
    /// Remembers the library chosen for the whole screen.
    ///
    /// # Errors
    /// SQLite refused.
    pub fn choose_library(&self, library: &LibraryId) -> Result<(), StoreError> {
        let library = String::from(library.clone());
        self.with(|conn| {
            conn.execute(
                "INSERT INTO setting (key, value) VALUES ('chosen_library', ?1)
                 ON CONFLICT (key) DO UPDATE SET value = ?1",
                params![library],
            )?;
            Ok(())
        })
    }

    /// Saves a library with its name (F12); a library saved again takes the new name.
    ///
    /// # Errors
    /// SQLite refused.
    pub fn save_library(&self, library: &LibraryId, name: &str) -> Result<(), StoreError> {
        let library = String::from(library.clone());
        self.with(|conn| {
            conn.execute(
                "INSERT INTO library (id, name) VALUES (?1, ?2)
                 ON CONFLICT (id) DO UPDATE SET name = ?2",
                params![library, name],
            )?;
            Ok(())
        })
    }

    /// The library chosen for the whole screen: the owner's own until another is chosen.
    ///
    /// # Errors
    /// SQLite refused.
    pub fn chosen_library(&self) -> Result<LibraryId, StoreError> {
        self.with(|conn| {
            let chosen: Option<String> = conn
                .query_row(
                    "SELECT value FROM setting WHERE key = 'chosen_library'",
                    [],
                    |row| row.get(0),
                )
                .optional()?;
            Ok(chosen.map_or(LibraryId::Own, LibraryId::from))
        })
    }
}
