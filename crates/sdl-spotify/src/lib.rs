//! Spotify sign-in (PKCE, remembered) and list/song listing, via `rspotify` (F4).
//!
//! # Web API calls
//!
//! Every page holds 50 entries (rspotify's default `pagination_chunks`). Calls per step, for `P`
//! playlists in the account and `n` songs in a ticked list:
//!
//! - Sign-in: 0 Web API calls (one request to Spotify's accounts service for the token).
//! - Choosing lists: `1` (`me`) `+ 1` (first saved-tracks page, limit 1, for the Liked Songs count)
//!   `+ max(1, ceil(P/50))` (`current_user_playlists`; each entry already carries its track total).
//! - Listing songs: `max(1, ceil(n/50))` per ticked list.
//!
//! No per-song call is made: track, artist and album endpoints are never called.

use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use futures::channel::mpsc::{self, Sender};
use futures::{SinkExt, StreamExt, TryStreamExt};
use rspotify::Token;
use rspotify::clients::pagination::Paginator;
use rspotify::clients::{BaseClient, OAuthClient};
use rspotify::http::HttpError;
use rspotify::model::{FullTrack, PlayableItem, PlaylistId, PlaylistItem, SavedTrack};
use rspotify::prelude::Id;
use rspotify::scopes;
use rspotify::{AuthCodePkceSpotify, ClientError, ClientResult};
use rspotify::{CallbackError, Config, Credentials, OAuth, TokenCallback};
mod keychain;
pub use keychain::SECRET_STORE;
use keychain::{Keychain, TokenStore};
use sdl_core::{
    Entry, ErrorInfo, LIKED_SONGS_ID, LIKED_SONGS_NAME, ListChoice, Page, Pages, Route, SongSource,
    WantedSong,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinSet;
use url::Url;

/// Redirect URI registered on the Spotify app; the local listener binds its port.
const REDIRECT_URI: &str = "http://127.0.0.1:9900/";
/// Items per page and per headline update; rspotify's default `pagination_chunks`.
const PAGE: usize = 50;
/// HTTP status for rate limiting.
const TOO_MANY_REQUESTS: u16 = 429;
/// HTTP status for a refused request.
const FORBIDDEN: u16 = 403;
/// Where the sign-in listener binds; the port of [`REDIRECT_URI`].
const LISTEN_ADDR: &str = "127.0.0.1:9900";
/// Scopes requested: the library and private playlists, read only.
const SCOPES: &str = "user-library-read playlist-read-private";
/// The most of a request the listener reads; the request line is all it needs.
const MAX_REQUEST: usize = 8192;
/// The page shown in the browser after a successful redirect.
const DONE_PAGE: &str = "<!doctype html><meta charset=\"utf-8\"><title>sdl</title>\
<p>Signed in. You can close this tab and return to sdl.</p>";
/// The page shown in the browser after a redirect carrying `error=`.
const REFUSED_PAGE: &str = "<!doctype html><meta charset=\"utf-8\"><title>sdl</title>\
<p>Sign-in did not complete. You can close this tab and return to sdl.</p>";

/// Errors from the Spotify crate.
#[derive(Debug, thiserror::Error)]
pub enum SpotifyError {
    /// Spotify answered HTTP 429 (`ClientError::Http(HttpError::StatusCode)`). The task ends; there is
    /// no retry. `retry_after` is the `Retry-After` header (seconds or an HTTP date), `None` when absent.
    #[error("Spotify rate limit reached")]
    RateLimited {
        /// How long Spotify asks the client to wait.
        retry_after: Option<Duration>,
    },
    /// Spotify answered HTTP 403; `reason` is the reason in the response body.
    #[error("Spotify refused the request: {reason}")]
    Forbidden {
        /// Spotify's reason.
        reason: String,
    },
    /// A list id could not be used as a Spotify playlist id.
    #[error("not a Spotify playlist id: {0}")]
    BadListId(String),
    /// The browser could not be opened for sign-in.
    #[error("could not open the browser: {0}")]
    Browser(std::io::Error),
    /// The browser redirect carried `error=` (for example `access_denied` when access is refused).
    #[error("Spotify sign-in did not complete: {0}")]
    SignInRefused(String),
    /// The sign-in listener could not bind or accept on `127.0.0.1:9900`.
    #[error("could not listen on {LISTEN_ADDR}: {0}")]
    Listen(std::io::Error),
    /// Any other `rspotify` failure.
    #[error("Spotify error: {0}")]
    Api(ClientError),
}

impl From<SpotifyError> for ErrorInfo {
    fn from(error: SpotifyError) -> Self {
        match error {
            SpotifyError::RateLimited { retry_after } => Self {
                message: "Spotify's rate limit was reached.".to_owned(),
                advice: retry_after.map_or_else(
                    || "Wait unknown. Try again later.".to_owned(),
                    |wait| format!("Wait {}, then sync again.", wait_text(wait)),
                ),
            },
            SpotifyError::Forbidden { reason } => Self {
                message: format!("Spotify refused the request: {reason}"),
                advice: "Check the app's settings on developer.spotify.com.".to_owned(),
            },
            SpotifyError::SignInRefused(_) | SpotifyError::Browser(_) | SpotifyError::Listen(_) => {
                Self {
                    message: error.to_string(),
                    advice: "Sync again to sign in.".to_owned(),
                }
            }
            SpotifyError::BadListId(_) => Self {
                message: error.to_string(),
                advice: "Try again later.".to_owned(),
            },
            SpotifyError::Api(_) => Self {
                message: "Spotify could not be reached or did not answer.".to_owned(),
                advice: "Try again later.".to_owned(),
            },
        }
    }
}

/// A wait as `1 h 30 min`, `5 min` or `42 s`, rounded up to the next unit shown.
fn wait_text(wait: Duration) -> String {
    let minutes = wait.as_secs().div_ceil(60);
    match (minutes / 60, minutes % 60) {
        _ if wait.as_secs() < 60 => format!("{} s", wait.as_secs()),
        (0, minutes) => format!("{minutes} min"),
        (hours, 0) => format!("{hours} h"),
        (hours, minutes) => format!("{hours} h {minutes} min"),
    }
}

/// Turn a failed rspotify call into the crate's error. A 429 reads `Retry-After`; a 403 reads
/// Spotify's reason from the response body (`{"error":{"message":..}}`, else the body text).
async fn classify(error: ClientError) -> SpotifyError {
    let ClientError::Http(http) = error else {
        return SpotifyError::Api(error);
    };
    let HttpError::StatusCode(response) = *http else {
        return SpotifyError::Api(ClientError::Http(http));
    };
    match response.status().as_u16() {
        TOO_MANY_REQUESTS => {
            let retry_after = response
                .headers()
                .get("retry-after")
                .and_then(|value| value.to_str().ok())
                .and_then(|value| parse_retry_after(value, SystemTime::now()));
            SpotifyError::RateLimited { retry_after }
        }
        FORBIDDEN => {
            let body = response.text().await.unwrap_or_default();
            SpotifyError::Forbidden {
                reason: reason_from_body(&body),
            }
        }
        _ => SpotifyError::Api(ClientError::Http(Box::new(HttpError::StatusCode(response)))),
    }
}

/// Spotify's reason in an error body: `error.message`, else the trimmed body text.
fn reason_from_body(body: &str) -> String {
    serde_json::from_str::<serde_json::Value>(body)
        .ok()
        .and_then(|json| json.pointer("/error/message")?.as_str().map(str::to_owned))
        .unwrap_or_else(|| body.trim().to_owned())
}

/// Await an rspotify call and classify its failure.
async fn api<T>(call: impl Future<Output = ClientResult<T>>) -> Result<T, SpotifyError> {
    match call.await {
        Ok(value) => Ok(value),
        Err(error) => Err(classify(error).await),
    }
}

/// `Retry-After` as delay-seconds or as an HTTP date (parsed with `httpdate`) relative to `now`.
/// A date in the past is a zero wait; anything unreadable is `None`.
fn parse_retry_after(value: &str, now: SystemTime) -> Option<Duration> {
    let value = value.trim();
    if let Ok(seconds) = value.parse::<u64>() {
        return Some(Duration::from_secs(seconds));
    }
    let at = httpdate::parse_http_date(value).ok()?;
    Some(at.duration_since(now).unwrap_or_default())
}

/// A signed-in Spotify session (`rspotify::AuthCodePkceSpotify`, `token_cached = false`). The
/// access token lives in memory; only the refresh token is kept, in the macOS Keychain.
#[derive(Debug)]
pub struct Session {
    client: AuthCodePkceSpotify,
    problem: Problem,
}

impl Session {
    /// The first Keychain write that failed since the session was made (or since this was last
    /// called), in plain words, or `None`. rspotify refreshes the access token by itself during a
    /// run and the client's token callback then rotates the stored refresh token; a failure there
    /// cannot stop the run, so it is kept here for the task to report once.
    #[must_use]
    pub fn keychain_problem(&self) -> Option<String> {
        take_problem(&self.problem)
    }
}

/// What [`resume`] found.
#[derive(Debug)]
pub enum Resumed {
    /// A signed-in session.
    Session(Box<Session>),
    /// The browser sign-in is needed: no stored token, the Keychain could not be read, or Spotify
    /// refused the stored token.
    BrowserNeeded {
        /// Why the Keychain could not be read, in plain words, or `None`.
        keychain_problem: Option<String>,
    },
}

/// Sign in without the browser (F4): read the refresh token from the macOS Keychain (service
/// `sdl`, account `spotify`) and exchange it with rspotify's refresh call. The new refresh token
/// Spotify returns replaces the stored one (the client's token callback writes it); when the
/// response carries none, the stored one stays in the Keychain and in the in-memory token so a
/// later automatic refresh still works.
///
/// Never starts the browser and never opens the sign-in listener.
///
/// # Errors
/// An API or network failure that is not a refusal ([`SpotifyError::Api`]). A refusal (HTTP 400 or
/// 401 from the token call) is `Ok(Resumed::BrowserNeeded { .. })`.
pub async fn resume(client_id: &str) -> Result<Resumed, SpotifyError> {
    resume_with(Arc::new(Keychain), client_id).await
}

/// [`resume`] over any [`TokenStore`].
async fn resume_with(store: Arc<dyn TokenStore>, client_id: &str) -> Result<Resumed, SpotifyError> {
    let reader = Arc::clone(&store);
    // A Keychain that cannot be read never fails a resume: the browser sign-in takes over.
    let stored = match tokio::task::spawn_blocking(move || reader.read()).await {
        Ok(Ok(Some(stored))) => stored,
        Ok(Err(reason)) => {
            return Ok(Resumed::BrowserNeeded {
                keychain_problem: Some(reason),
            });
        }
        Ok(Ok(None)) | Err(_) => {
            return Ok(Resumed::BrowserNeeded {
                keychain_problem: None,
            });
        }
    };
    let (client, problem) = new_client(client_id, store);
    set_token(
        &client,
        Token {
            refresh_token: Some(stored.clone()),
            ..Token::default()
        },
    )
    .await?;
    match client.refresh_token().await {
        Ok(()) => {}
        Err(error) if is_refusal(&error) => {
            return Ok(Resumed::BrowserNeeded {
                keychain_problem: take_problem(&problem),
            });
        }
        Err(error) => return Err(classify(error).await),
    }
    keep_refresh_token(&client, &stored).await?;
    Ok(Resumed::Session(Box::new(Session { client, problem })))
}

/// A browser sign-in that has begun: the browser is open and the listener is bound. Dropping it
/// cancels the sign-in and frees the port.
#[derive(Debug)]
pub struct PendingSignIn {
    client: AuthCodePkceSpotify,
    problem: Problem,
    listener: TcpListener,
}

impl PendingSignIn {
    /// Wait for the browser's redirect, answer it, and exchange its code for a token; the refresh
    /// token is stored in the Keychain by the client's token callback. The listener is dropped on
    /// every way out, so the port is freed.
    ///
    /// # Errors
    /// The redirect carried `error=` ([`SpotifyError::SignInRefused`]), the listener failed, or
    /// Spotify refused the token request.
    pub async fn finish(self) -> Result<Session, SpotifyError> {
        let Self {
            client,
            problem,
            listener,
        } = self;
        let code = wait_for_code(&listener, &client).await?;
        drop(listener);
        api(client.request_token(&code)).await?;
        Ok(Session { client, problem })
    }
}

/// Begin the browser sign-in (F4): the authorize URL from `get_authorize_url`, our own listener
/// bound on `127.0.0.1:9900`, and the browser opened with `open`.
///
/// # Errors
/// The listener could not bind, or the browser could not be opened.
pub async fn begin(client_id: &str) -> Result<PendingSignIn, SpotifyError> {
    begin_at(Arc::new(Keychain), client_id, LISTEN_ADDR, |url| {
        open::that_detached(url)
    })
    .await
}

async fn begin_at(
    store: Arc<dyn TokenStore>,
    client_id: &str,
    addr: &str,
    open_browser: impl FnOnce(&str) -> std::io::Result<()>,
) -> Result<PendingSignIn, SpotifyError> {
    let (mut client, problem) = new_client(client_id, store);
    let url = client.get_authorize_url(None).map_err(SpotifyError::Api)?;
    let listener = TcpListener::bind(addr)
        .await
        .map_err(SpotifyError::Listen)?;
    open_browser(&url).map_err(SpotifyError::Browser)?;
    Ok(PendingSignIn {
        client,
        problem,
        listener,
    })
}

/// The first reason a Keychain write failed, kept for the caller to show once.
type Problem = Arc<Mutex<Option<String>>>;

fn take_problem(problem: &Problem) -> Option<String> {
    problem.lock().ok()?.take()
}

/// Remember the refresh token of every token rspotify obtains (sign-in, the refresh at start and
/// each automatic refresh later), so the stored token is rotated after every refresh. A response
/// with no refresh token leaves the stored one alone. A failed write never fails the call: the
/// first reason is kept in `problem`.
fn rotate(store: &dyn TokenStore, problem: &Problem, token: &Token) {
    let Some(refresh) = token.refresh_token.as_deref() else {
        return;
    };
    if let Err(reason) = store.write(refresh)
        && let Ok(mut slot) = problem.lock()
    {
        slot.get_or_insert(reason);
    }
}

/// A PKCE client with the scopes and redirect, holding no token yet, and the slot where a
/// failed Keychain write is recorded. Its token callback rotates the stored refresh token.
fn new_client(client_id: &str, store: Arc<dyn TokenStore>) -> (AuthCodePkceSpotify, Problem) {
    let problem: Problem = Arc::default();
    let seen = Arc::clone(&problem);
    let oauth = OAuth {
        redirect_uri: REDIRECT_URI.to_owned(),
        scopes: scopes!(SCOPES),
        ..OAuth::default()
    };
    let config = Config {
        token_cached: false,
        token_callback_fn: Arc::new(Some(TokenCallback(Box::new(
            move |token| -> Result<(), CallbackError> {
                rotate(store.as_ref(), &seen, &token);
                Ok(())
            },
        )))),
        ..Config::default()
    };
    (
        AuthCodePkceSpotify::with_config(Credentials::new_pkce(client_id), oauth, config),
        problem,
    )
}

/// Replace the client's in-memory token.
async fn set_token(client: &AuthCodePkceSpotify, token: Token) -> Result<(), SpotifyError> {
    let token_slot = client.get_token();
    let Ok(mut guard) = token_slot.lock().await else {
        return Err(SpotifyError::Api(ClientError::InvalidToken));
    };
    *guard = Some(token);
    Ok(())
}

/// After a refresh: make sure the in-memory token still carries a refresh token (Spotify may omit
/// it, and rspotify would then fail its next refresh).
async fn keep_refresh_token(
    client: &AuthCodePkceSpotify,
    stored: &str,
) -> Result<(), SpotifyError> {
    let token_slot = client.get_token();
    let Ok(mut guard) = token_slot.lock().await else {
        return Err(SpotifyError::Api(ClientError::InvalidToken));
    };
    let token = guard
        .as_mut()
        .ok_or(SpotifyError::Api(ClientError::InvalidToken))?;
    token.refresh_token.get_or_insert_with(|| stored.to_owned());
    Ok(())
}

/// Whether a failed token call means Spotify refused the stored refresh token (HTTP 400 or 401).
fn is_refusal(error: &ClientError) -> bool {
    let ClientError::Http(http) = error else {
        return false;
    };
    matches!(
        http.as_ref(),
        HttpError::StatusCode(response) if matches!(response.status().as_u16(), 400 | 401)
    )
}

/// Accept connections until one carries a request with `code=` that rspotify's
/// `parse_response_code` accepts (state included), answer it with the "you can close this tab"
/// page and return the code. A request carrying `error=` ends sign-in as
/// [`SpotifyError::SignInRefused`] with that reason. Each connection is read on its own task, so an idle speculative
/// connection from the browser never blocks the real one; the tasks end with this future.
async fn wait_for_code(
    listener: &TcpListener,
    client: &AuthCodePkceSpotify,
) -> Result<String, SpotifyError> {
    let mut readers: JoinSet<Option<(TcpStream, String)>> = JoinSet::new();
    loop {
        tokio::select! {
            accepted = listener.accept() => {
                let (stream, _) = accepted.map_err(SpotifyError::Listen)?;
                readers.spawn(read_request_target(stream));
            }
            // Matched whole, then unpacked: a pattern that fails to match would disable this
            // branch for the rest of the `select!`, leaving a later redirect unread.
            Some(joined) = readers.join_next() => {
                let Ok(Some((mut stream, target))) = joined else {
                    continue;
                };
                let url = format!("http://{LISTEN_ADDR}{target}");
                // A failed reply below only means the tab went away; the outcome is already known.
                if let Some(code) = client.parse_response_code(&url) {
                    let _ = respond(&mut stream, "200 OK", DONE_PAGE).await;
                    return Ok(code);
                }
                if let Some(reason) = redirect_error(&url) {
                    let _ = respond(&mut stream, "200 OK", REFUSED_PAGE).await;
                    return Err(SpotifyError::SignInRefused(reason));
                }
                let _ = respond(&mut stream, "400 Bad Request", "").await;
            }
        }
    }
}

/// The `error` query parameter of a redirect URL, when present.
fn redirect_error(url: &str) -> Option<String> {
    Url::parse(url)
        .ok()?
        .query_pairs()
        .find(|(key, _)| key == "error")
        .map(|(_, value)| value.into_owned())
}

/// Read the request line of one connection. A request whose target carries `code=` or `error=` is
/// returned with its stream for the caller to answer; any other request is answered 404 here.
async fn read_request_target(mut stream: TcpStream) -> Option<(TcpStream, String)> {
    let mut buffer = Vec::new();
    let mut chunk = [0_u8; 1024];
    while !buffer.contains(&b'\n') && buffer.len() < MAX_REQUEST {
        let read = stream.read(&mut chunk).await.ok()?;
        if read == 0 {
            return None;
        }
        buffer.extend_from_slice(chunk.get(..read)?);
    }
    let text = String::from_utf8_lossy(&buffer);
    let target = text.lines().next()?.split_whitespace().nth(1)?.to_owned();
    if target.contains("code=") || target.contains("error=") {
        return Some((stream, target));
    }
    let _ = respond(&mut stream, "404 Not Found", "").await;
    None
}

/// Write a complete HTTP/1.1 response and close the connection.
async fn respond(stream: &mut TcpStream, status: &str, body: &str) -> std::io::Result<()> {
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes()).await?;
    stream.write_all(body.as_bytes()).await?;
    stream.shutdown().await
}

/// The lists offered for ticking: Liked Songs (count from the first saved-tracks page) and each
/// playlist the signed-in user owns (`me()`), with its song count.
///
/// # Errors
/// An API or network failure, or [`SpotifyError::RateLimited`].
pub async fn list_choices(session: &Session) -> Result<Vec<ListChoice>, SpotifyError> {
    let client = &session.client;
    let me = api(client.current_user()).await?;
    let first = api(client.current_user_saved_tracks_manual(None, Some(1), Some(0))).await?;
    let mut choices = vec![ListChoice {
        name: LIKED_SONGS_NAME.to_owned(),
        id: LIKED_SONGS_ID.to_owned(),
        count: usize::try_from(first.total).unwrap_or(usize::MAX),
    }];
    let owned: Vec<_> = match client
        .current_user_playlists()
        .try_filter(|playlist| std::future::ready(playlist.owner.id == me.id))
        .try_collect()
        .await
    {
        Ok(owned) => owned,
        Err(error) => return Err(classify(error).await),
    };
    choices.extend(owned.into_iter().map(|playlist| ListChoice {
        name: playlist.name,
        id: playlist.id.id().to_owned(),
        count: usize::try_from(playlist.items.total).unwrap_or(usize::MAX),
    }));
    Ok(choices)
}

/// Map a full track to a wanted song; local files (no Spotify id) are skipped.
fn to_song(track: &FullTrack) -> Option<WantedSong> {
    if track.is_local {
        return None;
    }
    let id = track.id.as_ref()?;
    let album_artist = track
        .album
        .artists
        .iter()
        .map(|a| a.name.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    Some(WantedSong {
        source: SongSource::Spotify {
            track_id: id.id().to_owned(),
        },
        title: track.name.clone(),
        artists: track.artists.iter().map(|a| a.name.clone()).collect(),
        album: Some(track.album.name.clone()).filter(|name| !name.is_empty()),
        album_artist: Some(album_artist).filter(|name| !name.is_empty()),
        track_number: Some(track.track_number),
        disc_number: u32::try_from(track.disc_number).ok(),
        date: track.album.release_date.clone(),
        isrc: track.external_ids.get("isrc").cloned(),
        duration: track.duration.to_std().ok().map(|length| {
            Duration::from_secs(
                length
                    .as_secs()
                    .saturating_add(u64::from(length.subsec_millis() >= 500)),
            )
        }),
        cover_url: track.album.images.first().map(|image| image.url.clone()),
    })
}

/// What one listed entry is.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Row {
    /// A song (boxed: it is far larger than the other variants).
    Song(Box<WantedSong>),
    /// Not a song: a local file, an episode, or a removed song (no item).
    NotASong,
    /// Spotify sent it, but it could not be read as a track or an episode.
    Unreadable,
}

impl From<Option<WantedSong>> for Row {
    fn from(song: Option<WantedSong>) -> Self {
        song.map_or(Self::NotASong, |song| Self::Song(Box::new(song)))
    }
}

/// What one playlist entry is.
fn playlist_entry(entry: PlaylistItem) -> Row {
    match entry.item {
        Some(PlayableItem::Track(track)) => to_song(&track).into(),
        Some(PlayableItem::Unknown(_)) => Row::Unreadable,
        Some(PlayableItem::Episode(_)) | None => Row::NotASong,
    }
}

/// One page of ours from the rows of one page of theirs: the songs in order, and how many rows
/// could not be read. Rows that are not songs (local files, episodes, removed songs) are left out
/// and not counted.
fn page_of<T>(rows: Vec<T>, row: impl Fn(T) -> Row) -> Page {
    let mut page = Page::default();
    for row in rows.into_iter().map(row) {
        match row {
            Row::Song(song) => page.entries.push(Entry::Wanted {
                song,
                route: Route::Search,
            }),
            Row::NotASong => {}
            Row::Unreadable => page.unreadable = page.unreadable.saturating_add(1),
        }
    }
    page
}

/// One page of a playlist listing as one of ours.
fn playlist_page(items: Vec<PlaylistItem>) -> Page {
    page_of(items, playlist_entry)
}

/// One page of the saved-tracks listing as one of ours.
fn saved_page(items: Vec<SavedTrack>) -> Page {
    page_of(items, |saved| to_song(&saved.track).into())
}

/// Send one page of ours per page of theirs. Ends quietly when the receiver is gone.
async fn forward<T>(
    items: Paginator<'_, ClientResult<T>>,
    sender: &mut Sender<Result<Page, ErrorInfo>>,
    to_page: impl Fn(Vec<T>) -> Page,
) -> Result<(), SpotifyError> {
    let mut pages = items.try_chunks(PAGE);
    loop {
        let page = match pages.try_next().await {
            Ok(Some(page)) => page,
            Ok(None) => return Ok(()),
            Err(error) => return Err(classify(error.1).await),
        };
        if sender.send(Ok(to_page(page))).await.is_err() {
            return Ok(());
        }
    }
}

/// The songs of one list, in list order, as a stream of pages: one of ours per page of
/// rspotify's paginators (50 a page). An error ends the stream as its last item. Dropping the
/// stream stops the listing.
///
/// Must be called inside a tokio runtime.
pub fn songs(session: &Session, list: &ListChoice) -> Pages {
    let (mut sender, receiver) = mpsc::channel(0);
    let client = session.client.clone();
    let list_id = list.id.clone();
    tokio::spawn(async move {
        let listed = if list_id == LIKED_SONGS_ID {
            forward(
                client.current_user_saved_tracks(None),
                &mut sender,
                saved_page,
            )
            .await
        } else {
            match PlaylistId::from_id(list_id.as_str()) {
                Ok(id) => {
                    forward(
                        client.playlist_items(id, None, None),
                        &mut sender,
                        playlist_page,
                    )
                    .await
                }
                Err(_) => Err(SpotifyError::BadListId(list_id)),
            }
        };
        if let Err(error) = listed {
            // The receiver being gone is the only way this fails, and then nobody is waiting.
            let _ = sender.send(Err(ErrorInfo::from(error))).await;
        }
    });
    receiver.boxed()
}

#[cfg(test)]
mod tests {
    use super::*;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    /// An in-memory stand-in for the Keychain: never touches the real one.
    #[derive(Default)]
    struct Memory {
        token: Mutex<Option<String>>,
        read_fails: bool,
        write_fails: bool,
    }

    impl Memory {
        fn holding(token: &str) -> Self {
            Self {
                token: Mutex::new(Some(token.to_owned())),
                ..Self::default()
            }
        }

        fn kept(&self) -> Option<String> {
            self.token.lock().ok()?.clone()
        }
    }

    impl TokenStore for Memory {
        fn read(&self) -> Result<Option<String>, String> {
            if self.read_fails {
                return Err("cannot read".to_owned());
            }
            Ok(self.kept())
        }

        fn write(&self, token: &str) -> Result<(), String> {
            if self.write_fails {
                return Err("cannot save".to_owned());
            }
            *self.token.lock().map_err(|_| "poisoned".to_owned())? = Some(token.to_owned());
            Ok(())
        }
    }

    fn token(refresh: Option<&str>) -> Token {
        Token {
            refresh_token: refresh.map(str::to_owned),
            ..Token::default()
        }
    }

    fn free_address() -> Result<String, std::io::Error> {
        let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
        Ok(listener.local_addr()?.to_string())
    }

    #[tokio::test]
    async fn dropping_a_pending_sign_in_frees_the_port_so_a_second_begin_succeeds() -> TestResult {
        let addr = free_address()?;
        let begin = || begin_at(Arc::new(Memory::default()), "client", &addr, |_| Ok(()));
        let first = begin().await?;
        assert!(
            matches!(begin().await, Err(SpotifyError::Listen(_))),
            "the first sign-in holds the port"
        );
        drop(first);
        let second = begin().await?;
        drop(second);
        Ok(())
    }

    /// What a browser does: send one request to the listener and read the whole reply.
    async fn visit(addr: &str, target: &str) -> Result<String, std::io::Error> {
        let mut stream = TcpStream::connect(addr).await?;
        stream
            .write_all(format!("GET {target} HTTP/1.1\r\n\r\n").as_bytes())
            .await?;
        let mut reply = Vec::new();
        stream.read_to_end(&mut reply).await?;
        Ok(String::from_utf8_lossy(&reply).into_owned())
    }

    #[tokio::test]
    async fn a_redirect_with_an_error_fails_the_sign_in_with_that_reason_after_a_request_with_no_code()
    -> TestResult {
        let addr = free_address()?;
        let pending = begin_at(Arc::new(Memory::default()), "client", &addr, |_| Ok(())).await?;
        let browser = async {
            let stray = visit(&addr, "/favicon.ico").await?;
            let refused = visit(&addr, "/?error=access_denied&state=s").await?;
            Ok::<_, std::io::Error>((stray, refused))
        };
        let waited = tokio::time::timeout(Duration::from_secs(5), async {
            tokio::join!(pending.finish(), browser)
        })
        .await;
        let (finished, replies) = waited.map_err(|_| "the sign-in never ended")?;
        let (stray, refused) = replies?;
        assert!(
            stray.starts_with("HTTP/1.1 404"),
            "answered, not ignored: {stray}"
        );
        assert!(refused.starts_with("HTTP/1.1 200 OK"));
        assert!(
            matches!(finished, Err(SpotifyError::SignInRefused(ref reason)) if reason == "access_denied"),
            "{finished:?}"
        );
        Ok(())
    }

    #[tokio::test]
    async fn a_keychain_that_cannot_be_read_does_not_fail_a_resume_and_the_browser_is_asked_for()
    -> TestResult {
        let store = Memory {
            read_fails: true,
            ..Memory::default()
        };
        let resumed = resume_with(Arc::new(store), "client").await?;
        assert!(
            matches!(resumed, Resumed::BrowserNeeded { keychain_problem: Some(ref reason) } if reason == "cannot read"),
            "{resumed:?}"
        );
        let empty = resume_with(Arc::new(Memory::default()), "client").await?;
        assert!(matches!(
            empty,
            Resumed::BrowserNeeded {
                keychain_problem: None
            }
        ));
        Ok(())
    }

    #[test]
    fn a_failed_api_call_is_shown_in_plain_words_without_the_library_error() {
        let notice = ErrorInfo::from(SpotifyError::Api(ClientError::InvalidToken));
        assert_eq!(
            notice.message,
            "Spotify could not be reached or did not answer."
        );
        assert!(!notice.message.contains("token"), "{}", notice.message);
    }

    #[test]
    fn a_refresh_replaces_the_stored_token() {
        let store = Memory::holding("old");
        let problem = Problem::default();
        rotate(&store, &problem, &token(Some("new")));
        assert_eq!(store.kept().as_deref(), Some("new"));
        assert_eq!(take_problem(&problem), None);
    }

    #[test]
    fn a_refresh_without_a_token_keeps_the_stored_one() {
        let store = Memory::holding("old");
        let problem = Problem::default();
        rotate(&store, &problem, &token(None));
        assert_eq!(store.kept().as_deref(), Some("old"));
    }

    #[test]
    fn a_failed_save_is_remembered_once_and_does_not_fail() {
        let store = Memory {
            write_fails: true,
            ..Memory::default()
        };
        let problem = Problem::default();
        rotate(&store, &problem, &token(Some("a")));
        rotate(&store, &problem, &token(Some("b")));
        assert_eq!(take_problem(&problem).as_deref(), Some("cannot save"));
        assert_eq!(take_problem(&problem), None);
    }

    #[test]
    fn a_keychain_write_that_fails_during_a_run_reaches_the_session_once() -> TestResult {
        let store = Arc::new(Memory {
            write_fails: true,
            ..Memory::default()
        });
        let (client, problem) = new_client("client", store);
        let session = Session { client, problem };
        assert_eq!(session.keychain_problem(), None);
        // A later automatic refresh: rspotify calls the token callback, which must not fail.
        let callback = session
            .client
            .get_config()
            .token_callback_fn
            .as_ref()
            .as_ref()
            .ok_or("no token callback")?;
        (callback.0)(token(Some("rotated")))?;
        (callback.0)(token(Some("again")))?;
        assert_eq!(session.keychain_problem().as_deref(), Some("cannot save"));
        assert_eq!(session.keychain_problem(), None);
        Ok(())
    }

    #[test]
    fn the_client_rotates_the_token_on_every_new_token() -> TestResult {
        let store = Arc::new(Memory::holding("old"));
        let (client, _problem) = new_client("client", store.clone());
        let callback = client
            .get_config()
            .token_callback_fn
            .as_ref()
            .as_ref()
            .ok_or("no token callback")?;
        (callback.0)(token(Some("rotated")))?;
        assert_eq!(store.kept().as_deref(), Some("rotated"));
        Ok(())
    }

    #[test]
    fn retry_after_seconds() {
        assert_eq!(
            parse_retry_after(" 42 ", SystemTime::UNIX_EPOCH),
            Some(Duration::from_secs(42))
        );
    }

    #[test]
    fn retry_after_http_date_is_relative_to_now() {
        // Thu, 01 Jan 1970 00:01:40 GMT is 100 s after the epoch.
        let date = "Thu, 01 Jan 1970 00:01:40 GMT";
        assert_eq!(
            parse_retry_after(date, SystemTime::UNIX_EPOCH),
            Some(Duration::from_secs(100))
        );
    }

    #[test]
    fn retry_after_date_in_the_past_is_zero() {
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(500);
        assert_eq!(
            parse_retry_after("Thu, 01 Jan 1970 00:01:40 GMT", now),
            Some(Duration::ZERO)
        );
    }

    #[test]
    fn retry_after_garbage_is_none() {
        assert_eq!(parse_retry_after("soon", SystemTime::UNIX_EPOCH), None);
    }

    #[test]
    fn forbidden_reason_comes_from_the_body() {
        let body =
            r#"{"error":{"status":403,"message":"Check settings on developer.spotify.com"}}"#;
        assert_eq!(
            reason_from_body(body),
            "Check settings on developer.spotify.com"
        );
        assert_eq!(reason_from_body(" plain text \n"), "plain text");
    }

    #[test]
    fn a_refusal_is_a_400_or_401_from_the_token_call_only() {
        assert!(!is_refusal(&ClientError::InvalidToken));
    }

    #[test]
    fn only_an_entry_that_cannot_be_read_counts_as_unreadable() {
        let entry = |item| {
            playlist_entry(PlaylistItem {
                item,
                ..PlaylistItem::default()
            })
        };
        let unreadable = PlayableItem::Unknown(serde_json::json!({"name": "no external_ids"}));
        assert_eq!(entry(Some(unreadable)), Row::Unreadable);
        assert_eq!(entry(None), Row::NotASong, "a removed song");
    }

    #[tokio::test]
    async fn a_connection_closed_empty_does_not_hide_the_redirect_behind_it() -> TestResult {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;
        let (client, _problem) = new_client("client", Arc::new(Memory::default()));
        let state = client.get_oauth().state.clone();
        // Both connections wait in the backlog before the listener runs; the first closes with no
        // request, the second carries the redirect a moment later.
        let empty = TcpStream::connect(addr).await?;
        let mut real = TcpStream::connect(addr).await?;
        let browser = async move {
            drop(empty);
            tokio::time::sleep(Duration::from_millis(200)).await;
            let request = format!("GET /?code=the-code&state={state} HTTP/1.1\r\n\r\n");
            real.write_all(request.as_bytes()).await?;
            let mut reply = Vec::new();
            real.read_to_end(&mut reply).await?;
            Ok::<_, std::io::Error>(reply)
        };
        let waited = tokio::time::timeout(Duration::from_secs(5), async {
            tokio::join!(wait_for_code(&listener, &client), browser)
        })
        .await;
        let (code, reply) = waited.map_err(|_| "the redirect was never read")?;
        assert_eq!(code?, "the-code");
        assert!(String::from_utf8_lossy(&reply?).starts_with("HTTP/1.1 200 OK"));
        Ok(())
    }

    fn recorded_track(id: &str, name: &str) -> String {
        format!(
            r#"{{"item":{{"album":{{"album_type":"album","artists":[{{"external_urls":{{}},"href":null,"id":null,"name":"Band"}}],
            "external_urls":{{}},"href":null,"id":null,"images":[{{"height":640,"url":"https://i/cover.jpg","width":640}}],
            "name":"Album","release_date":"2020-05-01"}},
            "artists":[{{"external_urls":{{}},"href":null,"id":null,"name":"Band"}},{{"external_urls":{{}},"href":null,"id":null,"name":"Guest"}}],
            "disc_number":1,"duration_ms":213400,"explicit":false,"external_ids":{{"isrc":"GBAAA2000001"}},
            "external_urls":{{}},"href":null,"id":"{id}","is_local":false,"name":"{name}","preview_url":null,
            "track_number":3,"type":"track"}},"is_local":false}}"#
        )
    }

    #[test]
    fn a_playlist_page_keeps_its_songs_in_order_and_counts_only_what_could_not_be_read()
    -> TestResult {
        let local = r#"{"item":{"album":{"artists":[],"external_urls":{},"images":[],"name":"","album_type":null,"href":null,"id":null},
            "artists":[],"disc_number":1,"duration_ms":1000,"explicit":false,"external_ids":{},"external_urls":{},
            "href":null,"id":null,"is_local":true,"name":"Local","preview_url":null,"track_number":1,"type":"track"},"is_local":true}"#;
        let json = format!(
            "[{},{local},{{\"item\":null,\"is_local\":false}},{{\"item\":{{\"name\":\"no external_ids\"}},\"is_local\":false}},{}]",
            recorded_track("4uLU6hMCjMI75M1A2tKUQC", "First"),
            recorded_track("5uLU6hMCjMI75M1A2tKUQC", "Second"),
        );
        let items: Vec<PlaylistItem> = serde_json::from_str(&json)?;
        let page = playlist_page(items);
        let song = |id: &str, title: &str| Entry::Wanted {
            song: Box::new(WantedSong {
                source: SongSource::Spotify {
                    track_id: id.to_owned(),
                },
                title: title.to_owned(),
                artists: vec!["Band".to_owned(), "Guest".to_owned()],
                album: Some("Album".to_owned()),
                album_artist: Some("Band".to_owned()),
                track_number: Some(3),
                disc_number: Some(1),
                date: Some("2020-05-01".to_owned()),
                isrc: Some("GBAAA2000001".to_owned()),
                duration: Some(Duration::from_secs(213)),
                cover_url: Some("https://i/cover.jpg".to_owned()),
            }),
            route: Route::Search,
        };
        assert_eq!(
            page,
            Page {
                entries: vec![
                    song("4uLU6hMCjMI75M1A2tKUQC", "First"),
                    song("5uLU6hMCjMI75M1A2tKUQC", "Second"),
                ],
                unreadable: 1,
            }
        );
        Ok(())
    }

    #[test]
    fn a_rate_limit_notice_shows_the_wait_or_says_it_is_unknown() {
        let notice = |retry_after| ErrorInfo::from(SpotifyError::RateLimited { retry_after });
        let known = notice(Some(Duration::from_mins(90)));
        assert_eq!(known.message, "Spotify's rate limit was reached.");
        assert_eq!(known.advice, "Wait 1 h 30 min, then sync again.");
        assert_eq!(notice(None).advice, "Wait unknown. Try again later.");
    }

    #[test]
    fn redirect_error_is_read_from_the_query() {
        assert_eq!(
            redirect_error("http://127.0.0.1:9900/?error=access_denied&state=s"),
            Some("access_denied".to_owned())
        );
        assert_eq!(
            redirect_error("http://127.0.0.1:9900/?code=c&state=s"),
            None
        );
    }
}
