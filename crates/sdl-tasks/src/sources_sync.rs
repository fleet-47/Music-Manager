//! Sources sync (F4, H6): asks each source for its pages and writes each page to the store as it
//! arrives.

use futures::StreamExt as _;
use sdl_core::{
    Claimed, Config, ErrorInfo, Format, ImportChoice, LIKED_SONGS_ID, LIKED_SONGS_NAME, Library,
    LibraryId, ListChoice, NoticeKind, Pages, Place, Source, SourceId, SourceKind,
};
use sdl_library::playlists;
use sdl_spotify::SpotifyError;
use sdl_store::Store;
use sdl_youtube::LinkKind;

use crate::runner::{Ctx, chosen};
use crate::{failure, now_secs};

/// A sources sync for the chosen library: each ticked source in turn.
pub(crate) async fn start(ctx: &Ctx, ticked: &[SourceId], import: Option<ImportChoice>) {
    let library = match chosen(ctx).await {
        Ok(library) => library,
        Err(info) => return ctx.notice(&info),
    };
    // The library's sources, and the Spotify lists the Sources form offered, to name the ticked
    // ones; the store holds both.
    let (known, offered) = {
        let (store, library) = (ctx.store.clone(), library.clone());
        let read = tokio::task::spawn_blocking(move || {
            let known = store.sources(&library)?;
            let offered = store
                .state(&library, now_secs())?
                .sources_form
                .map(|form| form.lists.to_vec())
                .unwrap_or_default();
            Ok::<_, sdl_store::StoreError>((known, offered))
        })
        .await;
        match read {
            Ok(Ok(read)) => read,
            Ok(Err(error)) => return ctx.notice(&failure::store(&error)),
            Err(_) => return,
        }
    };
    let sources: Vec<Source> = ticked
        .iter()
        .filter_map(|id| {
            known
                .iter()
                .find(|info| info.source.id == *id)
                .map(|info| info.source.clone())
                .or_else(|| {
                    (id.0 == LIKED_SONGS_ID).then(|| Source {
                        id: id.clone(),
                        kind: SourceKind::Liked,
                        name: LIKED_SONGS_NAME.to_owned(),
                        address: None,
                    })
                })
                .or_else(|| offered_playlist(&offered, id))
        })
        .filter(|source| !source.kind.is_collected())
        .collect();
    // Starting a sync saves the ticks of the listed sources: those not ticked are unticked.
    {
        let (store, library, ticked) = (ctx.store.clone(), library.clone(), sources.clone());
        // Held songs are searched for again at every sync (F3).
        let saved = tokio::task::spawn_blocking(move || {
            store.set_ticks(&library, &ticked)?;
            store.try_held_again(&library)
        });
        match saved.await {
            Ok(Ok(())) => ctx.touch(),
            Ok(Err(error)) => return ctx.notice(&failure::store(&error)),
            Err(_) => return,
        }
    }
    let mut unreadable = 0_usize;
    let mut rate_limited = false;
    for source in sources {
        // The entries the Sources form said the list has, when it said (F4).
        let expected = offered
            .iter()
            .find(|list| list.id == source.id.0)
            .and_then(|list| u64::try_from(list.count).ok());
        let pages = match pages_of(ctx, &library, &source).await {
            Ok(pages) => pages,
            Err(info) => {
                ctx.notice(&info);
                continue;
            }
        };
        let listed = list(ctx, &library, &source, pages, expected).await;
        unreadable = unreadable.saturating_add(listed.unreadable);
        if listed.rate_limited {
            rate_limited = true;
            break;
        }
    }
    // A rate limit ends the whole sync (F4): the import does not follow it.
    if let Some(choice) = import.filter(|_| !rate_limited) {
        match import_source(ctx, &library, choice).await {
            Ok(listed) => unreadable = unreadable.saturating_add(listed.unreadable),
            Err(info) => ctx.notice(&info),
        }
    }
    if unreadable > 0 {
        ctx.notice_of(NoticeKind::Skipped, &unreadable_notice(unreadable));
    }
    crate::runner::report_keychain(ctx);
}

/// The Spotify playlist the form offered under this ID, as a source.
fn offered_playlist(offered: &[ListChoice], id: &SourceId) -> Option<Source> {
    offered
        .iter()
        .find(|list| list.id == id.0)
        .map(|list| Source {
            id: id.clone(),
            kind: SourceKind::SpotifyPlaylist,
            name: list.name.clone(),
            address: None,
        })
}

/// Import from a player (F4, F10): the player is a collected source whose pages name the files
/// under its ticked folders.
async fn import_source(
    ctx: &Ctx,
    library: &LibraryId,
    choice: ImportChoice,
) -> Result<Listed, ErrorInfo> {
    let source = Source {
        id: SourceId(choice.player.id().to_owned()),
        kind: SourceKind::Player,
        name: choice.player.name.clone(),
        address: None,
    };
    let keys = delivered(ctx, library, std::slice::from_ref(&source.id)).await?;
    let pages = ctx
        .outside
        .import_pages(choice.player, choice.folders, keys);
    Ok(list(ctx, library, &source, pages, None).await)
}

/// The notice for entries a source could not read (F4).
fn unreadable_notice(count: usize) -> ErrorInfo {
    ErrorInfo {
        message: format!("{count} entries could not be read"),
        advice: "They were left out. Sync again later to try them again.".to_owned(),
    }
}

/// The ID of the one `Links` source every library has, for the songs of single links (F5).
const LINKS_ID: &str = "links";

/// A source's pages: Spotify's own, or a saved link playlist read again from its address.
async fn pages_of(ctx: &Ctx, library: &LibraryId, source: &Source) -> Result<Pages, ErrorInfo> {
    match (source.kind, &source.address) {
        (SourceKind::LinkPlaylist, Some(address)) => {
            let delivered = delivered(ctx, library, std::slice::from_ref(&source.id)).await?;
            Ok(ctx.outside.link(address, delivered).await?.pages)
        }
        (SourceKind::LinkPlaylist, None) => Err(ErrorInfo {
            message: format!("{} has no address to be listed from", source.name),
            advice: "Paste its link again.".to_owned(),
        }),
        _ => Ok(ctx.outside.spotify_pages(ListChoice {
            name: source.name.clone(),
            id: source.id.0.clone(),
            count: 0,
        })),
    }
}

/// The keys the sources `ids` have delivered.
async fn delivered(
    ctx: &Ctx,
    library: &LibraryId,
    ids: &[SourceId],
) -> Result<Vec<String>, ErrorInfo> {
    let (store, library, ids) = (ctx.store.clone(), library.clone(), ids.to_vec());
    tokio::task::spawn_blocking(move || {
        let mut keys = Vec::new();
        for id in &ids {
            keys.extend(store.delivered_keys(&library, id)?);
        }
        Ok(keys)
    })
    .await
    .map_err(|error| ErrorInfo {
        message: error.to_string(),
        advice: String::new(),
    })?
    .map_err(|error: sdl_store::StoreError| failure::store(&error))
}

/// Pasted links (F5): a playlist link becomes a saved, ticked source of its own; a single link's
/// song joins the library's `Links` source. A link that cannot be read is a notice and the others
/// go on.
pub(crate) async fn add_links(ctx: &Ctx, links: &[String]) {
    let library = match chosen(ctx).await {
        Ok(library) => library,
        Err(info) => return ctx.notice(&info),
    };
    let mut unreadable = 0_usize;
    for url in links {
        let outcome = add_link(ctx, &library, url).await;
        match outcome {
            Ok(listed) => unreadable = unreadable.saturating_add(listed.unreadable),
            Err(info) => ctx.notice(&info),
        }
    }
    if unreadable > 0 {
        ctx.notice_of(NoticeKind::Skipped, &unreadable_notice(unreadable));
    }
}

async fn add_link(ctx: &Ctx, library: &LibraryId, url: &str) -> Result<Listed, ErrorInfo> {
    let known = {
        let (store, library) = (ctx.store.clone(), library.clone());
        tokio::task::spawn_blocking(move || store.sources(&library))
            .await
            .map_err(|error| ErrorInfo {
                message: error.to_string(),
                advice: String::new(),
            })?
            .map_err(|error| failure::store(&error))?
    };
    let mut from = vec![SourceId(LINKS_ID.to_owned())];
    from.extend(
        known
            .iter()
            .filter(|info| info.source.address.as_deref() == Some(url))
            .map(|info| info.source.id.clone()),
    );
    let delivered = delivered(ctx, library, &from).await?;
    let linked = ctx.outside.link(url, delivered).await?;
    let source = match linked.kind {
        LinkKind::Playlist(source) => source,
        LinkKind::Song => Source {
            id: SourceId(LINKS_ID.to_owned()),
            kind: SourceKind::SingleLinks,
            name: "Links".to_owned(),
            address: None,
        },
    };
    Ok(list(ctx, library, &source, linked.pages, None).await)
}

/// How one source's listing ended.
struct Listed {
    /// Entries that could not be read.
    unreadable: usize,
    /// Spotify asked to wait: the whole sync ends.
    rate_limited: bool,
}

/// Whether `info` is Spotify's rate limit, the one error that ends a sync (F4).
fn is_rate_limit(info: &ErrorInfo) -> bool {
    info.message == ErrorInfo::from(SpotifyError::RateLimited { retry_after: None }).message
}

/// One source's listing: begin (with the entries the source has, when known), each page as it
/// arrives, finish.
async fn list(
    ctx: &Ctx,
    library: &LibraryId,
    source: &Source,
    mut pages: Pages,
    expected: Option<u64>,
) -> Listed {
    let mut listing = match ctx.store.begin_listing_of(library, source, expected) {
        Ok(listing) => listing,
        Err(error) => {
            ctx.notice(&failure::store(&error));
            return Listed {
                unreadable: 0,
                rate_limited: false,
            };
        }
    };
    ctx.touch();
    let mut unreadable = 0_usize;
    while let Some(next) = pages.next().await {
        let page = match next {
            Ok(page) => page,
            Err(info) => {
                // The listing is dropped unfinished: it keeps what it added and drops nothing.
                drop(listing);
                let rate_limited = is_rate_limit(&info);
                let kind = if rate_limited {
                    NoticeKind::RateLimit
                } else {
                    NoticeKind::Problem
                };
                ctx.notice_of(kind, &info);
                return Listed {
                    unreadable,
                    rate_limited,
                };
            }
        };
        unreadable = unreadable.saturating_add(page.unreadable);
        let added = tokio::task::spawn_blocking(move || {
            let added = listing.add_page(&page);
            (listing, added)
        })
        .await;
        let Ok((back, added)) = added else {
            return Listed {
                unreadable,
                rate_limited: false,
            };
        };
        listing = back;
        if let Err(error) = added {
            ctx.notice(&failure::store(&error));
            return Listed {
                unreadable,
                rate_limited: false,
            };
        }
        ctx.touch();
        ctx.wake_downloads();
    }
    let finished = tokio::task::spawn_blocking(move || listing.finish(now_secs())).await;
    if let Ok(Err(error)) = finished {
        ctx.notice(&failure::store(&error));
        return Listed {
            unreadable,
            rate_limited: false,
        };
    }
    let (store, config, library, source) = (
        ctx.store.clone(),
        ctx.config.clone(),
        library.clone(),
        source.clone(),
    );
    let written = tokio::task::spawn_blocking(move || {
        write_playlist(
            &store,
            &Library::resolve(&config, &library),
            &library,
            &source,
        )
    })
    .await;
    if let Ok(Err(info)) = written {
        ctx.notice(&info);
    }
    ctx.touch();
    Listed {
        unreadable,
        rate_limited: false,
    }
}

/// Rewrites the playlist file of each source of `landed`'s library that names the song.
pub(crate) fn rewrite_playlists_naming(
    store: &Store,
    config: &Config,
    landed: &Claimed,
) -> Result<(), ErrorInfo> {
    let library = Library::resolve(config, &landed.library);
    let place = Place::of(&library, &landed.song);
    let sources = store
        .sources(&landed.library)
        .map_err(|error| failure::store(&error))?;
    for info in sources.iter().filter(|info| info.file_name.is_some()) {
        let listed = store
            .source_songs(&landed.library, &info.source.id)
            .map_err(|error| failure::store(&error))?;
        if listed
            .songs
            .iter()
            .any(|song| Place::at(&library, &song.place) == place)
        {
            write_playlist(store, &library, &landed.library, &info.source)?;
        }
    }
    Ok(())
}

/// Writes `source`'s playlist file in the library's folder from the store's list of its songs
/// (F7): the real extension of a song that has a file, `.opus` otherwise.
fn write_playlist(
    store: &Store,
    library: &Library,
    id: &LibraryId,
    source: &Source,
) -> Result<(), ErrorInfo> {
    let listed = store
        .source_songs(id, &source.id)
        .map_err(|error| failure::store(&error))?;
    if listed.file_name.is_empty() {
        return Ok(());
    }
    let songs: Vec<(Place, Format)> = listed
        .songs
        .iter()
        .map(|song| {
            (
                Place::at(library, &song.place),
                song.format.unwrap_or(Format::Opus),
            )
        })
        .collect();
    playlists::write(library.root(), &listed.file_name, &source.name, &songs)
        .map_err(|error| failure::library(&error))
}
