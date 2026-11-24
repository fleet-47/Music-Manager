//! The two sides of the pipeline handle (F11).

use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::sync::watch;

use crate::{Command, Event, Snapshot};

/// The screen's side: send commands, receive events, read the latest snapshot.
#[derive(Debug)]
pub struct ScreenHandle {
    /// Commands to the pipeline.
    pub commands: UnboundedSender<Command>,
    /// Events from the pipeline.
    pub events: UnboundedReceiver<Event>,
    /// The latest snapshot.
    pub snapshot: watch::Receiver<Snapshot>,
}

/// The pipeline's side: receive commands, send events, publish snapshots.
#[derive(Debug)]
pub struct PipelineHandle {
    /// Commands from the screen.
    pub commands: UnboundedReceiver<Command>,
    /// Events to the screen.
    pub events: UnboundedSender<Event>,
    /// Publishes the snapshot.
    pub snapshot: watch::Sender<Snapshot>,
}

/// Make the two sides of the handle. The snapshot starts as [`Snapshot::default`].
#[must_use]
pub fn connect() -> (ScreenHandle, PipelineHandle) {
    let (command_tx, command_rx) = unbounded_channel();
    let (event_tx, event_rx) = unbounded_channel();
    let (snapshot_tx, snapshot_rx) = watch::channel(Snapshot::default());
    (
        ScreenHandle {
            commands: command_tx,
            events: event_rx,
            snapshot: snapshot_rx,
        },
        PipelineHandle {
            commands: command_rx,
            events: event_tx,
            snapshot: snapshot_tx,
        },
    )
}
