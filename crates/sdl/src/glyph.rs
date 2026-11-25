//! The glyphs that stand for kinds of things, once (F1).

use sdl_core::SourceKind;

/// The kind glyph of a source: Liked Songs `♥`, a Spotify playlist `≣`, a saved link playlist
/// `▶`, single links `⎘`, a player imported from `⇤`.
#[must_use]
pub const fn source(kind: SourceKind) -> &'static str {
    match kind {
        SourceKind::Liked => "♥",
        SourceKind::SpotifyPlaylist => "≣",
        SourceKind::LinkPlaylist => "▶",
        SourceKind::SingleLinks => "⎘",
        SourceKind::Player => "⇤",
    }
}
