//! When the loop next wakes with nothing to read (F2). One pure function decides it from the app;
//! with nothing running and no effect playing it says "never", and the loop waits on input and
//! the state alone.

use std::time::Duration;

use crate::app::{App, Popup, describe};

/// About 30 frames a second while an effect plays.
pub const FRAME: Duration = Duration::from_millis(33);

/// The spinner's step: downloads, a listing, a sync out or a busy form.
pub const SPINNER: Duration = Duration::from_millis(100);

/// How long until the next wake, or `None` when no timer is needed.
///
/// * an effect is playing: [`FRAME`];
/// * downloads, a listing, a sync out, a tools install or reading the library at start run, the
///   form on top is busy, or the attention list on top is loading: [`SPINNER`];
/// * the eject question is on top: until its countdown shows the next second;
/// * otherwise `None`. The genre stage starts no timer: its mark changes with the state.
///
/// The shortest applies.
#[must_use]
pub fn next_wake(app: &App) -> Option<Duration> {
    let sources = &app.state.sources;
    let top = app.popups.last().filter(|_| app.notice().is_none());
    let loading = matches!(top, Some(Popup::Attention { .. }))
        && !matches!(app.state.songs_open, Some(sdl_core::SongList::Attention(_)));
    let running = !sources.in_hand.is_empty()
        || sources.lines.iter().any(|line| line.being_listed)
        || app.state.destinations.sync_out_running
        || app.state.tools.installing
        || app.state.library.reading
        || loading;
    let busy = top
        .and_then(|popup| describe(&app.state, popup))
        .is_some_and(|(description, _)| description.busy.is_some());
    let countdown = match top {
        Some(Popup::Eject(question)) => Some(question.until_next_second(app.now)),
        _ => None,
    };
    [
        app.animating.then_some(FRAME),
        (running || busy).then_some(SPINNER),
        countdown,
    ]
    .into_iter()
    .flatten()
    .min()
}
