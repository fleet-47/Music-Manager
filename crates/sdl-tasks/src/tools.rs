//! The tools check (F13): which outside tools are missing, and installing them with mise.

use std::ffi::OsString;

use sdl_core::Tool;
use sdl_core::process::{self, ToolError};

/// The command a tool is found under on `PATH`, and the name mise installs it under.
const fn names(tool: Tool) -> (&'static str, &'static str) {
    match tool {
        Tool::YtDlp => ("yt-dlp", "yt-dlp"),
        Tool::Ffmpeg => ("ffmpeg", "conda:ffmpeg"),
        Tool::Deno => ("deno", "deno"),
    }
}

const ALL: [Tool; 3] = [Tool::YtDlp, Tool::Ffmpeg, Tool::Deno];

/// The tools that are not on `PATH`.
#[must_use]
pub(crate) fn missing() -> Vec<Tool> {
    ALL.into_iter()
        .filter(|tool| !process::on_path(names(*tool).0))
        .collect()
}

/// Run `mise install` for `tools`.
///
/// # Errors
/// What went wrong, in plain words: mise is missing, could not be run, or said why it failed.
pub(crate) async fn install(tools: &[Tool]) -> Result<(), String> {
    let mut args = vec![OsString::from("install")];
    args.extend(tools.iter().map(|tool| OsString::from(names(*tool).1)));
    process::run("mise", &args)
        .await
        .map(drop)
        .map_err(|error| match error {
            ToolError::Failed { reason, .. } => reason,
            other => other.to_string(),
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tools_map_to_the_names_mise_installs_them_under() {
        assert_eq!(names(Tool::Ffmpeg), ("ffmpeg", "conda:ffmpeg"));
        assert_eq!(names(Tool::YtDlp).1, "yt-dlp");
    }
}
