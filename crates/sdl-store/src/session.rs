//! Session state (F14): what belongs to one run of the app. It lives in a temporary table of the
//! same connection, so it is read with the rest of the state and is never written to the file.

use std::path::PathBuf;
use std::sync::Arc;

use rusqlite::{Connection, OptionalExtension, params};
use sdl_core::{
    DestinationId, DestinationsForm, Device, ErrorInfo, InstallOutcome, LibraryId, ListChoice,
    NoticeKind, PlanStatus, PlanSummary, SignInState, SongId, SourceId, SourcesForm, Tool,
    ToolsStatus,
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

use crate::sql::signed;
use crate::{Store, StoreError};

/// Which songs an open Review or attention list shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SongsOpen {
    /// Review: the held songs, of one source when it is given.
    Review(Option<SourceId>),
    /// The attention list: held and failed songs.
    Attention,
}

/// One piece of this run's state. Setting it replaces it; the empty value clears it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Session {
    /// Whether downloads are paused.
    DownloadsPaused(bool),
    /// The Sources form while it is open.
    SourcesForm(Option<SourcesForm>),
    /// The Destinations form while it is open.
    DestinationsForm(Option<DestinationsForm>),
    /// Review or the attention list while it is open.
    SongsOpen(Option<SongsOpen>),
    /// The player offered for eject.
    Eject(Option<Device>),
    /// The players seen right now.
    Players(Vec<Device>),
    /// The tools check.
    Tools(ToolsStatus),
    /// Whether a sync out runs.
    SyncOutRunning(bool),
    /// Whether an eject runs.
    Ejecting(bool),
    /// The libraries whose folders were found at start.
    LibrariesFound(Vec<LibraryId>),
    /// Whether the libraries' files are being read at start.
    ReadingLibrary(bool),
}

/// What the session holds, as the state needs it.
pub(crate) struct SessionRead {
    pub(crate) downloads_paused: bool,
    pub(crate) sources_form: Option<SourcesForm>,
    pub(crate) destinations_form: Option<DestinationsForm>,
    pub(crate) songs_open: Option<SongsOpen>,
    pub(crate) eject: Option<Device>,
    pub(crate) players: Vec<Device>,
    pub(crate) tools: ToolsStatus,
    pub(crate) running: Running,
    pub(crate) libraries_found: Vec<String>,
}

/// What runs now that the state says: a sync out, an eject, reading the libraries at start.
pub(crate) struct Running {
    pub(crate) sync_out: bool,
    pub(crate) ejecting: bool,
    pub(crate) reading_library: bool,
}

/// How far the sync out that runs has got, as the session keeps it: the songs in hand by ID.
#[derive(Serialize, Deserialize)]
pub(crate) struct SyncOutRow {
    pub(crate) destination: String,
    pub(crate) done: u64,
    pub(crate) total: u64,
    pub(crate) in_hand: Vec<String>,
}

/// The sync out's progress, while one has begun.
pub(crate) fn sync_out_row(conn: &Connection) -> Result<Option<SyncOutRow>, StoreError> {
    get_toml(conn, SYNC_OUT_PROGRESS)
}

/// The key the sync out's progress is kept under.
const SYNC_OUT_PROGRESS: &str = "sync_out_progress";

/// The text a notice kind is stored as.
const fn notice_kind_text(kind: NoticeKind) -> &'static str {
    match kind {
        NoticeKind::Problem => "problem",
        NoticeKind::RateLimit => "rate_limit",
        NoticeKind::Skipped => "skipped",
    }
}

/// The notice kind a stored text names.
pub(crate) fn notice_kind_of_text(text: &str) -> NoticeKind {
    match text {
        "rate_limit" => NoticeKind::RateLimit,
        "skipped" => NoticeKind::Skipped,
        _ => NoticeKind::Problem,
    }
}

#[derive(Serialize, Deserialize)]
struct DeviceRow {
    name: String,
    mount_point: String,
    volume_uuid: Option<String>,
    free_bytes: u64,
    size_bytes: Option<u64>,
    disk_image: bool,
    not_mounted: Option<String>,
}

impl From<&Device> for DeviceRow {
    fn from(device: &Device) -> Self {
        Self {
            name: device.name.clone(),
            mount_point: device.mount_point.to_string_lossy().into_owned(),
            volume_uuid: device.volume_uuid.clone(),
            free_bytes: device.free_bytes,
            size_bytes: device.size_bytes,
            disk_image: device.disk_image,
            not_mounted: device.not_mounted.clone(),
        }
    }
}

impl From<DeviceRow> for Device {
    fn from(row: DeviceRow) -> Self {
        Self {
            name: row.name,
            mount_point: PathBuf::from(row.mount_point),
            volume_uuid: row.volume_uuid,
            free_bytes: row.free_bytes,
            size_bytes: row.size_bytes,
            disk_image: row.disk_image,
            not_mounted: row.not_mounted,
        }
    }
}

#[derive(Serialize, Deserialize)]
struct DevicesRow {
    devices: Vec<DeviceRow>,
}

#[derive(Serialize, Deserialize)]
struct FoundRow {
    libraries: Vec<String>,
}

#[derive(Serialize, Deserialize)]
struct ListRow {
    name: String,
    id: String,
    count: usize,
}

#[derive(Serialize, Deserialize)]
struct SourcesFormRow {
    sign_in: String,
    lists: Vec<ListRow>,
    folders: Vec<String>,
}

#[derive(Serialize, Deserialize)]
struct PlanRow {
    files: usize,
    bytes: u64,
    estimated: bool,
    already: usize,
    missing: usize,
    free_bytes: Option<u64>,
    refusal: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct DestinationsFormRow {
    playlists: Vec<String>,
    folders: Vec<String>,
    working: bool,
    plan: Option<PlanRow>,
}

#[derive(Serialize, Deserialize)]
struct ToolsRow {
    missing: Vec<String>,
    not_on_path_yet: bool,
    failed: Option<String>,
    installing: bool,
}

const fn sign_in_text(state: &SignInState) -> &'static str {
    match state {
        SignInState::Checking => "checking",
        SignInState::NeedsBrowser => "needs_browser",
        SignInState::WaitingForBrowser => "waiting_for_browser",
        SignInState::SignedIn => "signed_in",
    }
}

fn sign_in_of_text(text: &str) -> SignInState {
    match text {
        "checking" => SignInState::Checking,
        "needs_browser" => SignInState::NeedsBrowser,
        "waiting_for_browser" => SignInState::WaitingForBrowser,
        _ => SignInState::SignedIn,
    }
}

const fn tool_text(tool: Tool) -> &'static str {
    match tool {
        Tool::YtDlp => "yt-dlp",
        Tool::Ffmpeg => "ffmpeg",
        Tool::Deno => "deno",
    }
}

fn tool_of_text(text: &str) -> Option<Tool> {
    match text {
        "yt-dlp" => Some(Tool::YtDlp),
        "ffmpeg" => Some(Tool::Ffmpeg),
        "deno" => Some(Tool::Deno),
        _ => None,
    }
}

fn songs_open_text(open: &SongsOpen) -> String {
    match open {
        SongsOpen::Review(None) => "review".to_owned(),
        SongsOpen::Review(Some(source)) => format!("review:{}", source.0),
        SongsOpen::Attention => "attention".to_owned(),
    }
}

fn songs_open_of_text(text: &str) -> SongsOpen {
    match text.strip_prefix("review:") {
        Some(source) => SongsOpen::Review(Some(SourceId(source.to_owned()))),
        None if text == "review" => SongsOpen::Review(None),
        None => SongsOpen::Attention,
    }
}

fn set(conn: &Connection, key: &str, value: Option<String>) -> Result<(), StoreError> {
    match value {
        Some(value) => conn.execute(
            "INSERT INTO session (key, value) VALUES (?1, ?2)
             ON CONFLICT (key) DO UPDATE SET value = ?2",
            params![key, value],
        )?,
        None => conn.execute("DELETE FROM session WHERE key = ?1", [key])?,
    };
    Ok(())
}

fn get(conn: &Connection, key: &str) -> Result<Option<String>, StoreError> {
    Ok(conn
        .query_row("SELECT value FROM session WHERE key = ?1", [key], |row| {
            row.get(0)
        })
        .optional()?)
}

fn get_toml<T: DeserializeOwned>(conn: &Connection, key: &str) -> Result<Option<T>, StoreError> {
    get(conn, key)?
        .map(|text| toml::from_str(&text).map_err(StoreError::from))
        .transpose()
}

fn flag(on: bool) -> Option<String> {
    on.then(|| "1".to_owned())
}

fn devices_row(devices: &[Device]) -> DevicesRow {
    DevicesRow {
        devices: devices.iter().map(DeviceRow::from).collect(),
    }
}

impl Store {
    /// Adds a notice: an error, a problem or a rate limit, shown until it is dismissed.
    ///
    /// # Errors
    /// SQLite refused.
    pub fn add_notice(&self, notice: &ErrorInfo) -> Result<(), StoreError> {
        self.add_notice_of(NoticeKind::Problem, notice)
    }

    /// Adds a notice of a kind (F1): the screen titles it by its kind.
    ///
    /// # Errors
    /// SQLite refused.
    pub fn add_notice_of(&self, kind: NoticeKind, notice: &ErrorInfo) -> Result<(), StoreError> {
        self.with(|conn| {
            conn.execute(
                "INSERT INTO notice (kind, message, advice) VALUES (?1, ?2, ?3)",
                params![notice_kind_text(kind), notice.message, notice.advice],
            )?;
            Ok(())
        })
    }

    /// Begins a sync out's progress (F10): to `destination`, writing `total` files, none
    /// settled and none in hand.
    ///
    /// # Errors
    /// SQLite refused.
    pub fn begin_sync_out(
        &self,
        destination: &DestinationId,
        total: u64,
    ) -> Result<(), StoreError> {
        let row = SyncOutRow {
            destination: destination.0.clone(),
            done: 0,
            total,
            in_hand: Vec::new(),
        };
        let text = toml::to_string(&row)?;
        self.with(|conn| set(conn, SYNC_OUT_PROGRESS, Some(text)))
    }

    /// The songs whose files the sync out takes in hand.
    ///
    /// # Errors
    /// SQLite refused.
    pub fn sync_out_take(&self, songs: &[SongId]) -> Result<(), StoreError> {
        self.change_sync_out(|row| {
            row.in_hand.extend(songs.iter().map(|song| song.0.clone()));
        })
    }

    /// A song whose file the sync out puts back to wait, unwritten.
    ///
    /// # Errors
    /// SQLite refused.
    pub fn sync_out_put_back(&self, song: &SongId) -> Result<(), StoreError> {
        self.change_sync_out(|row| row.in_hand.retain(|held| *held != song.0))
    }

    /// A song whose file the sync out settled: written, there already, or failed.
    ///
    /// # Errors
    /// SQLite refused.
    pub fn sync_out_settle(&self, song: &SongId) -> Result<(), StoreError> {
        self.change_sync_out(|row| {
            row.in_hand.retain(|held| *held != song.0);
            row.done = row.done.saturating_add(1);
        })
    }

    /// Ends the sync out's progress.
    ///
    /// # Errors
    /// SQLite refused.
    pub fn end_sync_out(&self) -> Result<(), StoreError> {
        self.with(|conn| set(conn, SYNC_OUT_PROGRESS, None))
    }

    /// Changes the sync out's progress in one step; with none begun, nothing.
    fn change_sync_out(&self, change: impl FnOnce(&mut SyncOutRow)) -> Result<(), StoreError> {
        self.with(|conn| {
            let Some(mut row) = sync_out_row(conn)? else {
                return Ok(());
            };
            change(&mut row);
            set(conn, SYNC_OUT_PROGRESS, Some(toml::to_string(&row)?))
        })
    }

    /// Dismisses the notice with this number ([`sdl_core::Notice::id`]); a number that is not
    /// there changes nothing.
    ///
    /// # Errors
    /// SQLite refused.
    pub fn dismiss_notice(&self, id: u64) -> Result<(), StoreError> {
        self.with(|conn| {
            conn.execute("DELETE FROM notice WHERE n = ?1", [signed(id)])?;
            Ok(())
        })
    }

    /// Sets one piece of this run's state, replacing what was there.
    ///
    /// # Errors
    /// SQLite refused.
    pub fn set_session(&self, piece: Session) -> Result<(), StoreError> {
        let (key, value) = encode(piece)?;
        self.with(|conn| set(conn, key, value))
    }

    /// Changes the Sources form while it is open, in one step: a form that is closed stays
    /// closed.
    ///
    /// # Errors
    /// SQLite refused.
    pub fn update_sources_form(
        &self,
        change: impl FnOnce(&mut SourcesForm),
    ) -> Result<(), StoreError> {
        self.with(|conn| {
            let Some(mut form) = sources_form(conn)? else {
                return Ok(());
            };
            change(&mut form);
            let (key, value) = encode(Session::SourcesForm(Some(form)))?;
            set(conn, key, value)
        })
    }

    /// Changes the Destinations form while it is open, in one step: a form that is closed stays
    /// closed.
    ///
    /// # Errors
    /// SQLite refused.
    pub fn update_destinations_form(
        &self,
        change: impl FnOnce(&mut DestinationsForm),
    ) -> Result<(), StoreError> {
        self.with(|conn| {
            let Some(mut form) = destinations_form(conn)? else {
                return Ok(());
            };
            change(&mut form);
            let (key, value) = encode(Session::DestinationsForm(Some(form)))?;
            set(conn, key, value)
        })
    }
}

/// The key a piece of session state is kept under, and its value; none clears it.
fn encode(piece: Session) -> Result<(&'static str, Option<String>), StoreError> {
    Ok({
        match piece {
            Session::DownloadsPaused(paused) => ("paused", flag(paused)),
            Session::SyncOutRunning(running) => ("sync_out", flag(running)),
            Session::Ejecting(running) => ("ejecting", flag(running)),
            Session::ReadingLibrary(reading) => ("reading_library", flag(reading)),
            Session::LibrariesFound(libraries) => (
                "libraries_found",
                Some(toml::to_string(&FoundRow {
                    libraries: libraries.into_iter().map(String::from).collect(),
                })?),
            ),
            Session::SongsOpen(open) => ("songs_open", open.as_ref().map(songs_open_text)),
            Session::SourcesForm(form) => (
                "sources_form",
                form.map(|form| {
                    toml::to_string(&SourcesFormRow {
                        sign_in: sign_in_text(&form.sign_in).to_owned(),
                        lists: form
                            .lists
                            .iter()
                            .map(|list| ListRow {
                                name: list.name.clone(),
                                id: list.id.clone(),
                                count: list.count,
                            })
                            .collect(),
                        folders: form.folders.to_vec(),
                    })
                })
                .transpose()?,
            ),
            Session::DestinationsForm(form) => (
                "destinations_form",
                form.map(|form| {
                    let (working, plan) = match &form.plan {
                        None => (false, None),
                        Some(PlanStatus::Working) => (true, None),
                        Some(PlanStatus::Ready(plan)) => (
                            false,
                            Some(PlanRow {
                                files: plan.files,
                                bytes: plan.bytes,
                                estimated: plan.estimated,
                                already: plan.already,
                                missing: plan.missing,
                                free_bytes: plan.free_bytes,
                                refusal: plan.refusal.clone(),
                            }),
                        ),
                    };
                    toml::to_string(&DestinationsFormRow {
                        playlists: form.playlists.to_vec(),
                        folders: form.folders.to_vec(),
                        working,
                        plan,
                    })
                })
                .transpose()?,
            ),
            Session::Eject(device) => (
                "eject",
                device
                    .map(|device| toml::to_string(&DeviceRow::from(&device)))
                    .transpose()?,
            ),
            Session::Players(devices) => (
                "players",
                (!devices.is_empty())
                    .then(|| toml::to_string(&devices_row(&devices)))
                    .transpose()?,
            ),
            Session::Tools(tools) => (
                "tools",
                (tools != ToolsStatus::default())
                    .then(|| {
                        toml::to_string(&ToolsRow {
                            missing: tools
                                .missing
                                .iter()
                                .map(|tool| tool_text(*tool).to_owned())
                                .collect(),
                            not_on_path_yet: tools.install == Some(InstallOutcome::NotOnPathYet),
                            failed: match &tools.install {
                                Some(InstallOutcome::Failed(said)) => Some(said.clone()),
                                _ => None,
                            },
                            installing: tools.installing,
                        })
                    })
                    .transpose()?,
            ),
        }
    })
}

/// The Sources form while it is open.
fn sources_form(conn: &Connection) -> Result<Option<SourcesForm>, StoreError> {
    Ok(
        get_toml::<SourcesFormRow>(conn, "sources_form")?.map(|row| SourcesForm {
            sign_in: sign_in_of_text(&row.sign_in),
            lists: row
                .lists
                .into_iter()
                .map(|list| ListChoice {
                    name: list.name,
                    id: list.id,
                    count: list.count,
                })
                .collect::<Vec<_>>()
                .into(),
            folders: Arc::from(row.folders),
        }),
    )
}

/// The Destinations form while it is open.
fn destinations_form(conn: &Connection) -> Result<Option<DestinationsForm>, StoreError> {
    Ok(
        get_toml::<DestinationsFormRow>(conn, "destinations_form")?.map(|row| DestinationsForm {
            playlists: Arc::from(row.playlists),
            folders: Arc::from(row.folders),
            plan: if row.working {
                Some(PlanStatus::Working)
            } else {
                row.plan.map(|plan| {
                    PlanStatus::Ready(PlanSummary {
                        files: plan.files,
                        bytes: plan.bytes,
                        estimated: plan.estimated,
                        already: plan.already,
                        missing: plan.missing,
                        free_bytes: plan.free_bytes,
                        refusal: plan.refusal,
                    })
                })
            },
        }),
    )
}

/// Reads every piece of this run's state.
pub(crate) fn read(conn: &Connection) -> Result<SessionRead, StoreError> {
    let sources_form = sources_form(conn)?;
    let destinations_form = destinations_form(conn)?;
    let tools =
        get_toml::<ToolsRow>(conn, "tools")?.map_or_else(ToolsStatus::default, |row| ToolsStatus {
            missing: row
                .missing
                .iter()
                .filter_map(|name| tool_of_text(name))
                .collect(),
            install: match (row.not_on_path_yet, row.failed) {
                (_, Some(said)) => Some(InstallOutcome::Failed(said)),
                (true, None) => Some(InstallOutcome::NotOnPathYet),
                (false, None) => None,
            },
            installing: row.installing,
        });
    Ok(SessionRead {
        downloads_paused: get(conn, "paused")?.is_some(),
        sources_form,
        destinations_form,
        songs_open: get(conn, "songs_open")?.map(|text| songs_open_of_text(&text)),
        eject: get_toml::<DeviceRow>(conn, "eject")?.map(Device::from),
        players: get_toml::<DevicesRow>(conn, "players")?
            .map(|row| row.devices.into_iter().map(Device::from).collect())
            .unwrap_or_default(),
        tools,
        running: Running {
            sync_out: get(conn, "sync_out")?.is_some(),
            ejecting: get(conn, "ejecting")?.is_some(),
            reading_library: get(conn, "reading_library")?.is_some(),
        },
        libraries_found: get_toml::<FoundRow>(conn, "libraries_found")?
            .map(|row| row.libraries)
            .unwrap_or_default(),
    })
}
