//! What the screen asks of the pipeline (F11), and the Destinations form's conversation.

use crate::{Destination, DestinationChoice, Device, LibraryId, ReviewChoice, SongId, SourceId};

/// A request for something a form offers before it can be answered (F10, F11).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Offer {
    /// The players, mounted or not. Answered with `EventKind::Devices`.
    Devices,
    /// The playlists of the chosen library. Answered with `EventKind::Playlists`.
    Playlists,
    /// The top-level folders of a player. Answered with `EventKind::Folders`.
    Folders(Device),
}

/// What the Destinations form answers: a destination and what is sent there. The pipeline replies
/// with a plan (`EventKind::Plan`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DestinationAnswer {
    /// Where the music goes.
    pub destination: Destination,
    /// What is sent and how.
    pub choice: DestinationChoice,
}

/// A player to import from and the top-level folders ticked on it (F4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportChoice {
    /// The player.
    pub player: Device,
    /// Its ticked top-level folders.
    pub folders: Vec<String>,
}

/// One message from the screen to the pipeline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Open the Sources form: sign in, then send the lists.
    OpenSources,
    /// Start a sources sync with the ticked sources and the import choice.
    StartSourcesSync {
        /// The ticked sources.
        ticked: Vec<SourceId>,
        /// The player to import from, when one is chosen.
        import: Option<ImportChoice>,
    },
    /// Add pasted links.
    AddLinks(Vec<String>),
    /// Apply review choices.
    ApplyReview(Vec<(SongId, ReviewChoice)>),
    /// Pause downloads: songs in hand go back to wanted.
    PauseDownloads,
    /// Resume downloads.
    ResumeDownloads,
    /// Ask for genres again.
    AskGenresAgain,
    /// Choose a library.
    ChooseLibrary(LibraryId),
    /// Make a library by this name.
    MakeLibrary(String),
    /// A form asks for something before it can be answered.
    Offer(Offer),
    /// The Destinations form's answer, which asks for a plan.
    Answer(DestinationAnswer),
    /// Go: start the planned sync out, or continue to the browser sign-in.
    Go,
    /// Leave the form without starting.
    Cancel,
    /// Stop the sync out; the file in hand is finished.
    StopSyncOut,
    /// Eject this player.
    Eject(Device),
    /// Install the missing tools.
    InstallTools,
    /// Quit.
    Quit,
}
