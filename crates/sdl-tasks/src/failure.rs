//! Errors as the plain words of a notice or a failed song: what went wrong, and what to do.

use sdl_core::ErrorInfo;
use sdl_devices::DevicesError;
use sdl_library::LibraryError;
use sdl_store::StoreError;
use sdl_youtube::YoutubeError;

/// The notice for a failure of the store.
pub(crate) fn store(error: &StoreError) -> ErrorInfo {
    ErrorInfo {
        message: error.to_string(),
        advice: "Check that the settings folder has free space, then try again.".to_owned(),
    }
}

/// The notice for a failure of `YouTube` matching or fetching.
pub(crate) fn youtube(error: &YoutubeError) -> ErrorInfo {
    let advice = match error {
        YoutubeError::YtDlpNotFound => "Start sdl with `mise run tui` so it is on PATH.",
        YoutubeError::YtDlp(_) | YoutubeError::Listing(_) => {
            "Check the link, then try again. If it keeps failing, run `mise upgrade` to update yt-dlp."
        }
        YoutubeError::Search(_) => "Check the internet connection, then try again.",
        YoutubeError::Io(_) => {
            "Check that the music folder exists and has free space, then try again."
        }
    };
    ErrorInfo {
        message: error.to_string(),
        advice: advice.to_owned(),
    }
}

/// The notice for a failure of the library crate (tags, converter).
pub(crate) fn library(error: &LibraryError) -> ErrorInfo {
    let advice = match error {
        LibraryError::FfmpegNotFound => "Start sdl with `mise run tui` so it is on PATH.",
        LibraryError::Full { .. } => {
            "Free some space there or pick fewer songs, then try again. The files already written stay."
        }
        LibraryError::Ffmpeg { .. } => "Check that the file plays, then try again.",
        LibraryError::MusicBrainz(_) => "Check the internet connection, then try again.",
        LibraryError::Io { .. } | LibraryError::Tag { .. } | LibraryError::Task(_) => {
            "Check that the folder named above exists and has free space, then try again."
        }
    };
    ErrorInfo {
        message: error.to_string(),
        advice: advice.to_owned(),
    }
}

/// One sentence for a failed song: what happened and what to do.
pub(crate) fn sentence(info: &ErrorInfo) -> String {
    format!("{}. {}", info.message.trim_end_matches('.'), info.advice)
}

/// The notice for a failure of a player or destination.
pub(crate) fn devices(error: &DevicesError) -> ErrorInfo {
    let advice = match error {
        DevicesError::Diskutil { .. } | DevicesError::Watch(_) => {
            "Check that the device is still plugged in, then try again."
        }
        DevicesError::Library(inner) => return library(inner),
        DevicesError::Io { .. } => {
            "Check that the device is still plugged in and has free space, then try again."
        }
    };
    ErrorInfo {
        message: error.to_string(),
        advice: advice.to_owned(),
    }
}
