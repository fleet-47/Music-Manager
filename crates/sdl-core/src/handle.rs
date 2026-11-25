//! The two ends of the pipeline handle (F11): commands one way, the state the other.

use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::sync::watch;

use crate::{Command, State};

/// The screen's side: send commands, watch the state.
#[derive(Debug)]
pub struct ScreenHandle {
    /// Commands to the pipeline.
    pub commands: UnboundedSender<Command>,
    /// The latest state.
    pub state: watch::Receiver<State>,
}

/// The pipeline's side: receive commands, publish the state.
#[derive(Debug)]
pub struct PipelineHandle {
    /// Commands from the screen.
    pub commands: UnboundedReceiver<Command>,
    /// Publishes the state.
    pub state: watch::Sender<State>,
}

/// Make the two sides of the handle. The state starts as [`State::default`].
#[must_use]
pub fn connect() -> (ScreenHandle, PipelineHandle) {
    let (command_tx, command_rx) = unbounded_channel();
    let (state_tx, state_rx) = watch::channel(State::default());
    (
        ScreenHandle {
            commands: command_tx,
            state: state_rx,
        },
        PipelineHandle {
            commands: command_rx,
            state: state_tx,
        },
    )
}
