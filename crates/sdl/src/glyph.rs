//! The glyphs that stand for states and kinds of things, once (F1). Every glyph is one cell wide
//! and has text presentation, so no terminal draws it two cells wide or as a coloured emoji.

use sdl_core::SourceKind;

/// Done at this stage: downloaded, has its genre, or there on a destination.
pub const DONE: &str = "✓";
/// Held for the owner's choice in Review.
pub const HELD: &str = "⚑";
/// Failed.
pub const FAILED: &str = "✗";
/// Waiting for this stage: queued, waiting for a genre, or to copy.
pub const WAITING: &str = "⧗";
/// Asked for a genre and none found.
pub const NONE_FOUND: &str = "∅";
/// A player that is plugged in.
pub const PLUGGED_IN: &str = "●";
/// A player that is away.
pub const AWAY: &str = "○";
/// A folder destination.
pub const FOLDER: &str = "▸";

/// The kind glyph of a source: Liked Songs `♥`, a Spotify playlist `≣`, a saved link playlist
/// `▶`, single links `↗`, a player imported from `⇤`.
#[must_use]
pub const fn source(kind: SourceKind) -> &'static str {
    match kind {
        SourceKind::Liked => "♥",
        SourceKind::SpotifyPlaylist => "≣",
        SourceKind::LinkPlaylist => "▶",
        SourceKind::SingleLinks => "↗",
        SourceKind::Player => "⇤",
    }
}
