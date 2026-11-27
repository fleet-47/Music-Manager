//! The stage loop (H4): run over a fixed list, with plain functions as jobs.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use sdl_core::ErrorInfo;
use sdl_tasks::stage::{Queue, run};
use tokio::sync::Notify;

type TestResult = Result<(), Box<dyn std::error::Error>>;

/// A fixed list of numbers as a queue: what it settled and released is kept for the test to read.
#[derive(Default)]
struct List {
    waiting: Mutex<Vec<u32>>,
    settled: Mutex<Vec<(u32, String)>>,
    released: Mutex<Vec<u32>>,
    changed: Notify,
}

impl List {
    fn of(items: &[u32]) -> Arc<Self> {
        let list = Self::default();
        *list.waiting.lock().unwrap_or_else(PoisonError::into_inner) =
            items.iter().rev().copied().collect();
        Arc::new(list)
    }

    fn add(&self, items: &[u32]) {
        let mut waiting = self.waiting.lock().unwrap_or_else(PoisonError::into_inner);
        for item in items.iter().rev() {
            waiting.insert(0, *item);
        }
    }

    fn settled(&self) -> Vec<(u32, String)> {
        self.settled
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Waits until `count` items are settled.
    async fn settled_count(&self, count: usize) -> Result<Vec<(u32, String)>, String> {
        let waiting = async {
            loop {
                let notified = self.changed.notified();
                if self.settled().len() >= count {
                    return self.settled();
                }
                notified.await;
            }
        };
        tokio::time::timeout(Duration::from_secs(2), waiting)
            .await
            .map_err(|_| {
                format!(
                    "fewer than {count} items were settled in 2 s: {:?}",
                    self.settled()
                )
            })
    }
}

impl Queue for List {
    type Item = u32;
    type Outcome = String;

    fn claim(&self, how_many: usize) -> Result<Vec<u32>, ErrorInfo> {
        let mut waiting = self.waiting.lock().unwrap_or_else(PoisonError::into_inner);
        let keep = waiting.len().saturating_sub(how_many);
        let mut taken = waiting.split_off(keep);
        taken.reverse();
        Ok(taken)
    }

    fn release(&self, item: &u32) {
        self.released
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(*item);
    }

    fn settle(&self, item: &u32, outcome: String) -> Result<(), ErrorInfo> {
        self.settled
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((*item, outcome));
        self.changed.notify_waiters();
        Ok(())
    }
}

#[tokio::test]
async fn a_job_runs_on_every_item_and_each_outcome_is_settled_back_to_the_queue() -> TestResult {
    let list = List::of(&[1, 2, 3]);
    let stage = run(
        Arc::clone(&list),
        |n| async move { Ok(format!("done {n}")) },
        1,
    );
    let settled = list.settled_count(3).await?;
    assert_eq!(
        settled,
        [
            (1, "done 1".to_owned()),
            (2, "done 2".to_owned()),
            (3, "done 3".to_owned())
        ]
    );
    stage.abort().await.map_err(|info| info.message)?;
    Ok(())
}

#[tokio::test]
async fn the_stage_never_runs_more_jobs_at_once_than_the_number_it_was_given() -> TestResult {
    let list = List::of(&[1, 2, 3, 4, 5, 6]);
    let running = Arc::new(AtomicUsize::new(0));
    let most = Arc::new(AtomicUsize::new(0));
    let job = {
        let (running, most) = (Arc::clone(&running), Arc::clone(&most));
        move |n: u32| {
            let (running, most) = (Arc::clone(&running), Arc::clone(&most));
            async move {
                let now = running.fetch_add(1, Ordering::SeqCst).saturating_add(1);
                most.fetch_max(now, Ordering::SeqCst);
                tokio::time::sleep(Duration::from_millis(10)).await;
                running.fetch_sub(1, Ordering::SeqCst);
                Ok(format!("done {n}"))
            }
        }
    };
    let stage = run(Arc::clone(&list), job, 2);
    list.settled_count(6).await?;
    assert_eq!(most.load(Ordering::SeqCst), 2);
    stage.abort().await.map_err(|info| info.message)?;
    Ok(())
}

#[tokio::test]
async fn the_stage_waits_when_its_queue_is_empty_and_goes_on_when_told_there_is_more() -> TestResult
{
    let list = List::of(&[]);
    let stage = run(
        Arc::clone(&list),
        |n| async move { Ok(format!("done {n}")) },
        2,
    );
    tokio::time::sleep(Duration::from_millis(50)).await;
    list.add(&[7, 8]);
    stage.more();
    let mut settled = list.settled_count(2).await?;
    settled.sort();
    assert_eq!(
        settled,
        [(7, "done 7".to_owned()), (8, "done 8".to_owned())]
    );
    stage.abort().await.map_err(|info| info.message)?;
    Ok(())
}

/// Counts how many jobs were dropped before they finished.
struct Dropped(Arc<AtomicUsize>);

impl Drop for Dropped {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

#[tokio::test]
async fn abort_drops_the_jobs_in_hand_and_releases_their_items_and_settles_nothing() -> TestResult {
    let list = List::of(&[1, 2]);
    let started = Arc::new(AtomicUsize::new(0));
    let dropped = Arc::new(AtomicUsize::new(0));
    let job = {
        let (started, dropped) = (Arc::clone(&started), Arc::clone(&dropped));
        move |_: u32| {
            let guard = Dropped(Arc::clone(&dropped));
            started.fetch_add(1, Ordering::SeqCst);
            async move {
                let _guard = guard;
                std::future::pending::<Result<String, ErrorInfo>>().await
            }
        }
    };
    let stage = run(Arc::clone(&list), job, 2);
    while started.load(Ordering::SeqCst) < 2 {
        tokio::task::yield_now().await;
    }
    stage.abort().await.map_err(|info| info.message)?;
    let mut released = list
        .released
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    released.sort_unstable();
    assert_eq!(released, [1, 2]);
    assert_eq!(dropped.load(Ordering::SeqCst), 2);
    assert_eq!(list.settled(), Vec::<(u32, String)>::new());
    Ok(())
}

#[tokio::test]
async fn drain_lets_the_jobs_in_hand_finish_and_settle_and_claims_no_further_item() -> TestResult {
    let list = List::of(&[1, 2, 3]);
    let started = Arc::new(AtomicUsize::new(0));
    let gate = Arc::new(tokio::sync::Semaphore::new(0));
    let job = {
        let (started, gate) = (Arc::clone(&started), Arc::clone(&gate));
        move |n: u32| {
            let (started, gate) = (Arc::clone(&started), Arc::clone(&gate));
            async move {
                started.fetch_add(1, Ordering::SeqCst);
                gate.acquire()
                    .await
                    .map_err(|error| ErrorInfo {
                        message: error.to_string(),
                        advice: String::new(),
                    })?
                    .forget();
                Ok(format!("done {n}"))
            }
        }
    };
    let stage = run(Arc::clone(&list), job, 2);
    while started.load(Ordering::SeqCst) < 2 {
        tokio::task::yield_now().await;
    }
    let draining = tokio::spawn(stage.drain());
    tokio::time::sleep(Duration::from_millis(20)).await;
    gate.add_permits(3);
    tokio::time::timeout(Duration::from_secs(2), draining)
        .await??
        .map_err(|info| info.message)?;
    let mut settled = list.settled();
    settled.sort();
    assert_eq!(
        settled,
        [(1, "done 1".to_owned()), (2, "done 2".to_owned())]
    );
    assert_eq!(
        *list.waiting.lock().unwrap_or_else(PoisonError::into_inner),
        [3]
    );
    assert!(
        list.released
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_empty()
    );
    Ok(())
}

#[tokio::test]
async fn a_stage_stopping_error_releases_the_items_in_hand_claims_no_more_and_comes_out_of_the_loop()
-> TestResult {
    let list = List::of(&[1, 2, 3]);
    let job = |n: u32| async move {
        if n == 1 {
            tokio::time::sleep(Duration::from_millis(20)).await;
            Err(ErrorInfo {
                message: "yt-dlp was not found on PATH".to_owned(),
                advice: "Start sdl with `mise run tui`.".to_owned(),
            })
        } else {
            std::future::pending::<Result<String, ErrorInfo>>().await
        }
    };
    let stage = run(Arc::clone(&list), job, 2);
    let ended = tokio::time::timeout(Duration::from_secs(2), stage.finished()).await?;
    assert_eq!(
        ended.err().map(|info| info.message),
        Some("yt-dlp was not found on PATH".to_owned())
    );
    let mut released = list
        .released
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    released.sort_unstable();
    assert_eq!(released, [1, 2]);
    assert_eq!(
        *list.waiting.lock().unwrap_or_else(PoisonError::into_inner),
        [3]
    );
    assert_eq!(list.settled(), Vec::<(u32, String)>::new());
    Ok(())
}
