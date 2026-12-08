//! The stage loop (H4, F11): one loop that every stage runs through. Given a queue, a job and a
//! number, it claims up to that many items, runs the job on each, settles each outcome back to
//! the queue and claims again. With an empty queue it waits until told there is more.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use futures::stream::{FuturesUnordered, StreamExt as _};
use sdl_core::ErrorInfo;
use tokio::sync::{Notify, watch};
use tokio::task::JoinHandle;

/// Where a stage's items come from and where their outcomes go.
pub(crate) trait Queue: Send + Sync + 'static {
    /// One item of work.
    type Item: Clone + Send + 'static;
    /// What a job answers for one item.
    type Outcome: Send + 'static;

    /// Gives up to `how_many` items, which are in hand until settled or released.
    ///
    /// # Errors
    /// The queue could not be read; the stage stops with this error.
    fn claim(&self, how_many: usize) -> Result<Vec<Self::Item>, ErrorInfo>;

    /// Undoes a claim.
    fn release(&self, item: &Self::Item);

    /// Records the outcome of one item.
    ///
    /// # Errors
    /// The outcome could not be recorded; the stage stops with this error.
    fn settle(&self, item: &Self::Item, outcome: Self::Outcome) -> Result<(), ErrorInfo>;
}

/// What the loop is told to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Run,
    Drain,
    Abort,
}

/// A running stage. Dropping it aborts the stage.
#[derive(Debug)]
pub(crate) struct Stage {
    steer: watch::Sender<Mode>,
    more: Arc<Notify>,
    in_hand: Arc<AtomicUsize>,
    task: JoinHandle<Result<(), ErrorInfo>>,
}

/// Runs `job` on the items of `queue`, `how_many` at a time.
pub(crate) fn run<Q, J, Fut>(queue: Arc<Q>, job: J, how_many: usize) -> Stage
where
    Q: Queue,
    J: Fn(Q::Item) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = Result<Q::Outcome, ErrorInfo>> + Send + 'static,
{
    let more = Arc::new(Notify::new());
    let in_hand = Arc::new(AtomicUsize::new(0));
    let (steer, orders) = watch::channel(Mode::Run);
    Stage {
        task: tokio::spawn(drive(
            queue,
            job,
            how_many,
            Arc::clone(&more),
            orders,
            Arc::clone(&in_hand),
        )),
        steer,
        more,
        in_hand,
    }
}

/// The loop itself: serves the queue, then releases whatever is still in hand, whichever way it
/// ended.
async fn drive<Q, J, Fut>(
    queue: Arc<Q>,
    job: J,
    how_many: usize,
    more: Arc<Notify>,
    orders: watch::Receiver<Mode>,
    count: Arc<AtomicUsize>,
) -> Result<(), ErrorInfo>
where
    Q: Queue,
    J: Fn(Q::Item) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = Result<Q::Outcome, ErrorInfo>> + Send + 'static,
{
    let mut in_hand: HashMap<u64, Q::Item> = HashMap::new();
    let ended = serve(&*queue, &job, how_many, &more, orders, &mut in_hand, &count).await;
    for item in in_hand.values() {
        queue.release(item);
    }
    count.store(0, Ordering::SeqCst);
    ended
}

/// Claims, runs and settles until told to end or stopped by an error. The jobs are dropped when
/// this returns, before the caller releases their items.
async fn serve<Q, J, Fut>(
    queue: &Q,
    job: &J,
    how_many: usize,
    more: &Notify,
    mut orders: watch::Receiver<Mode>,
    in_hand: &mut HashMap<u64, Q::Item>,
    count: &AtomicUsize,
) -> Result<(), ErrorInfo>
where
    Q: Queue,
    J: Fn(Q::Item) -> Fut,
    Fut: Future<Output = Result<Q::Outcome, ErrorInfo>>,
{
    let mut jobs = FuturesUnordered::new();
    let mut next_id = 0_u64;
    let mut draining = false;
    loop {
        if draining && jobs.is_empty() {
            return Ok(());
        }
        let free = how_many.saturating_sub(jobs.len());
        if free > 0 && !draining {
            for item in queue.claim(free)? {
                let id = next_id;
                next_id = next_id.wrapping_add(1);
                in_hand.insert(id, item.clone());
                jobs.push(async move { (id, job(item).await) });
            }
            count.store(in_hand.len(), Ordering::SeqCst);
        }
        tokio::select! {
            Some((id, outcome)) = jobs.next(), if !jobs.is_empty() => {
                if let Some(item) = in_hand.get(&id) {
                    queue.settle(item, outcome?)?;
                    in_hand.remove(&id);
                    count.store(in_hand.len(), Ordering::SeqCst);
                }
            }
            () = more.notified() => {}
            // A sender that is gone, like an abort, ends the stage.
            _ = orders.changed() => {
                let now = *orders.borrow();
                if now == Mode::Drain {
                    draining = true;
                } else if now == Mode::Abort || orders.has_changed().is_err() {
                    return Ok(());
                }
            }
        }
    }
}

impl Stage {
    /// The signal that tells the stage there is more in its queue, for others to hold.
    #[must_use]
    pub(crate) fn waker(&self) -> Arc<Notify> {
        Arc::clone(&self.more)
    }

    /// How many jobs the stage has in hand now.
    #[must_use]
    pub(crate) fn in_hand(&self) -> usize {
        self.in_hand.load(Ordering::SeqCst)
    }

    /// Tells the stage there is more in its queue.
    pub(crate) fn more(&self) {
        self.more.notify_one();
    }

    /// Waits until the stage ends by itself, without consuming it. It must not be polled again
    /// once it has answered.
    ///
    /// # Errors
    /// The error that stopped the stage.
    pub(crate) async fn ended(&mut self) -> Result<(), ErrorInfo> {
        (&mut self.task).await.unwrap_or(Ok(()))
    }

    /// Waits until the stage ends by itself, which it does only with an error.
    ///
    /// # Errors
    /// The error that stopped the stage.
    #[cfg(test)]
    pub(crate) async fn finished(self) -> Result<(), ErrorInfo> {
        self.task.await.unwrap_or(Ok(()))
    }

    /// Lets the jobs in hand finish and settle, claims no further item, and ends the stage.
    ///
    /// # Errors
    /// The error a job or the queue ended the stage with.
    pub(crate) async fn drain(self) -> Result<(), ErrorInfo> {
        self.steer.send_replace(Mode::Drain);
        self.task.await.unwrap_or(Ok(()))
    }

    /// Stops the stage: the jobs in hand are dropped and their items released, and nothing is
    /// settled for them.
    ///
    /// # Errors
    /// The error the stage had already ended with, if it had one.
    pub(crate) async fn abort(self) -> Result<(), ErrorInfo> {
        self.steer.send_replace(Mode::Abort);
        self.task.await.unwrap_or(Ok(()))
    }
}
