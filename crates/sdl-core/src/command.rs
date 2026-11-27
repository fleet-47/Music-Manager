//! What the screen asks of the pipeline (F11).

use crate::{Destination, DestinationChoice, Device, LibraryId, ReviewChoice, SongId, SourceId};

/// The destination and choices the Destinations form has on show. Sending them asks the pipeline
/// for a plan (F10).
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

/// One message from the screen to the pipeline: every command F11 lists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Open the Sources form.
    OpenSources,
    /// Close the Sources form.
    CloseSources,
    /// Continue to the browser sign-in.
    ContinueSignIn,
    /// Cancel the browser sign-in.
    CancelSignIn,
    /// Start a sources sync with the ticked sources and the import choice.
    StartSourcesSync {
        /// The ticked sources.
        ticked: Vec<SourceId>,
        /// The player to import from, when one is chosen.
        import: Option<ImportChoice>,
    },
    /// The player chosen under Import from in the Sources form, or none. The pipeline answers
    /// with that player's top-level folders in the state ([`crate::SourcesForm::folders`]).
    ChooseImportPlayer(Option<Device>),
    /// Add pasted links.
    AddLinks(Vec<String>),
    /// Open Review, for one source's held songs or for all of them.
    OpenReview(Option<SourceId>),
    /// Close Review.
    CloseReview,
    /// Apply review choices.
    ApplyReview(Vec<(SongId, ReviewChoice)>),
    /// Open the attention list.
    OpenAttention,
    /// Close the attention list.
    CloseAttention,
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
    /// Open the Destinations form.
    OpenDestinations,
    /// Close the Destinations form.
    CloseDestinations,
    /// The destination and choices on show, which asks for a plan.
    ShowDestination(DestinationAnswer),
    /// Start the planned sync out.
    StartSyncOut,
    /// Stop the sync out; the file in hand is finished.
    StopSyncOut,
    /// Eject this player.
    Eject(Device),
    /// Keep the offered player mounted.
    KeepMounted,
    /// Dismiss the notice with this number ([`crate::Notice::id`]).
    DismissNotice(u64),
    /// Install the missing tools.
    InstallTools,
    /// Quit.
    Quit,
}
