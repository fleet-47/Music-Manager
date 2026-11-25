//! `YouTube` Music matching (`innertube-rs`), link reading and fetching (the `yt-dlp` binary, run
//! through `sdl_core::process`).
//!
//! - [`matching`] (F3): a wanted song against `YouTube` Music, returning a match or the candidates
//!   held for review.
//! - [`fetch`] (F3): one link's audio as a finished temp file, as Opus or as served.
//! - [`pages`] (F5): what a pasted link is and the songs it lists, as pages.

mod fetch;
mod link;
mod matching;

pub use fetch::{Audio, Fetched, fetch};
pub use link::{LinkKind, Linked, pages, route};
pub use matching::Matcher;

/// Run the real `yt-dlp` and return what it printed on stdout.
async fn ytdlp(args: Vec<std::ffi::OsString>) -> Result<Vec<u8>, YoutubeError> {
    Ok(sdl_core::process::run("yt-dlp", &args).await?)
}

/// Errors from the `YouTube` crate. Messages are plain words fit for the error popup.
#[derive(Debug, thiserror::Error)]
pub enum YoutubeError {
    /// The `YouTube` Music search client could not be made.
    #[error("YouTube Music search failed: {0}")]
    Search(String),
    /// The `yt-dlp` binary could not be started because it is not on `PATH`.
    #[error("yt-dlp was not found on PATH")]
    YtDlpNotFound,
    /// `yt-dlp` ran and failed; carries the last `ERROR:` line of its stderr.
    #[error("yt-dlp failed: {0}")]
    YtDlp(String),
    /// `yt-dlp`'s JSON listing could not be read.
    #[error("could not read yt-dlp's listing: {0}")]
    Listing(String),
    /// File system or process failure.
    #[error("file or process error: {0}")]
    Io(#[from] std::io::Error),
}

impl From<sdl_core::process::ToolError> for YoutubeError {
    fn from(error: sdl_core::process::ToolError) -> Self {
        use sdl_core::process::ToolError;
        match error {
            ToolError::NotFound(_) => Self::YtDlpNotFound,
            ToolError::Failed { reason, .. } => Self::YtDlp(reason),
            ToolError::Io { source, .. } => Self::Io(source),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_tool_reads_as_not_on_path() {
        let error = YoutubeError::from(sdl_core::process::ToolError::NotFound("yt-dlp".to_owned()));
        assert_eq!(error.to_string(), "yt-dlp was not found on PATH");
    }
}
