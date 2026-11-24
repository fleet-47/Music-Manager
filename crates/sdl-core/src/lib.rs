//! Shared types for `sdl`: the wanted song, match outcome, library layout and playlist model,
//! libraries, presets, task events and config.
//! Library crates depend on this crate only, never on each other (`sdl-devices` also on
//! `sdl-library`).

pub mod command;
pub mod config;
pub mod destination;
pub mod device;
pub mod event;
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
pub mod snapshot;
pub mod song;
mod storage;
pub mod words;

pub use command::{Command, DestinationAnswer, ImportChoice, Offer};
pub use config::{Config, ConfigError};
pub use destination::{Destination, DestinationChoice, DestinationId, DestinationKind};
pub use device::{Device, Selection};
pub use event::{
    ErrorInfo, Event, EventKind, LIKED_SONGS_ID, LIKED_SONGS_NAME, ListChoice, PlanSummary,
    SignInState,
};
pub use format::Format;
pub use handle::{PipelineHandle, ScreenHandle, connect};
pub use library::{Library, LibraryId, NewLibraryError};
pub use matching::{Candidate, MatchOutcome};
pub use pipeline::{
    Attention, AttentionKind, Claimed, DownloadOutcome, GenreOutcome, HeldSong, Listing,
    ListingEntry, ReviewChoice, Route, SongId, Source, SourceId, SourceKind, Stage,
};
pub use place::{Place, library_files};
pub use playlist::Playlist;
pub use preset::{Preset, Quality};
pub use snapshot::{
    DestinationLine, DestinationsCard, InstallOutcome, LibraryCard, LibraryGenres, LibrarySummary,
    Snapshot, SourceCounts, SourceLine, SourcesCard, Tool, ToolsStatus,
};
pub use song::{SongSource, WantedSong};
