//! Shared types for `sdl`: the wanted song, match outcome, library layout and playlist model,
//! libraries, presets, the state, the commands and config.
//! Library crates depend on this crate only, never on each other (`sdl-devices` also on
//! `sdl-library`).

pub mod command;
pub mod config;
pub mod destination;
pub mod device;
pub mod format;
pub mod handle;
pub mod landing;
pub mod library;
pub mod matching;
pub mod pipeline;
pub mod place;
pub mod playlist;
pub mod preset;
pub mod process;
pub mod scratch;
pub mod shown;
pub mod song;
pub mod state;
mod storage;
pub mod words;

pub use command::{Command, DestinationAnswer, ImportChoice};
pub use config::{Config, ConfigError};
pub use destination::{Destination, DestinationChoice, DestinationId, DestinationKind};
pub use device::{Device, Selection};
pub use format::Format;
pub use handle::{PipelineHandle, ScreenHandle, connect};
pub use library::{Library, LibraryId, NewLibraryError};
pub use matching::{Candidate, MatchOutcome};
pub use pipeline::{
    Attention, AttentionKind, Claimed, DownloadOutcome, Entry, GenreOutcome, HeldSong, Page, Pages,
    ReviewChoice, Route, SongId, Source, SourceId, SourceKind, Stage,
};
pub use place::{Place, library_files};
pub use playlist::Playlist;
pub use preset::{Preset, Quality};
pub use scratch::ScratchFolder;
pub use shown::{
    ErrorInfo, LIKED_SONGS_ID, LIKED_SONGS_NAME, ListChoice, Notice, NoticeKind, PlanSummary,
    SignInState,
};
pub use song::{SongSource, WantedSong};
pub use state::{
    DestinationLine, DestinationsCard, DestinationsForm, FINISHED_MINUTES, Finished,
    InstallOutcome, LibraryCard, LibraryGenres, LibrarySummary, Listed, PlanStatus, SongList,
    SourceCounts, SourceLine, SourcesCard, SourcesForm, State, SyncOutProgress, Tool, ToolsStatus,
};
