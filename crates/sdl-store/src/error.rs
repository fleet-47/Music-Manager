//! What can go wrong in the store.

/// A store call failed.
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    /// SQLite refused.
    #[error("the store's database failed: {0}")]
    Sqlite(#[from] rusqlite::Error),
    /// The schema could not be brought up to date.
    #[error("the store's schema could not be updated: {0}")]
    Migration(#[from] rusqlite_migration::Error),
    /// A song could not be written down.
    #[error("a song could not be stored: {0}")]
    Encode(#[from] toml::ser::Error),
    /// A stored song could not be read back.
    #[error("a stored song could not be read: {0}")]
    Decode(#[from] toml::de::Error),
    /// The link's own audio was chosen for a song that did not come from a link.
    #[error("only a song that came from a link has audio of its own")]
    NotFromALink,
    /// An old settings file could not be read or renamed.
    #[error("{path} could not be imported: {message}")]
    File {
        /// The file.
        path: String,
        /// What went wrong.
        message: String,
    },
}
