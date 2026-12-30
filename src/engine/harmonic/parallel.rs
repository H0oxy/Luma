//! Overlap catalogue lookups with sampling without increasing either
//! stage's resource budget. Change admission only when a track finishes.
use super::{Duration, Engine, SCAN_BUDGET};

// Aborting an async job cannot stop a running blocking closure. Keep
// its permit inside that closure so rapid toggles never stack full sorts.
// A cancelled waiter leaves the queue before it can allocate a matrix.
pub(super) async fn rank<T: Send + 'static>(
    sort: impl FnOnce(&dyn Fn() -> bool) -> T + Send + 'static,
) -> Result<T, tokio::task::JoinError> {
    static SLOT: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
    let permit = SLOT
        .acquire()
        .await
        .expect("ranking semaphore is never closed");
    // Dropping the waiting future closes this receiver. The worker
    // releases the permit itself, after its last bounded piece of work.
    let (watch, _interest) = tokio::sync::oneshot::channel::<()>();
    tokio::task::spawn_blocking(move || {
        let _slot = permit;
        sort(&|| watch.is_closed())
    })
    .await
}

pub(super) struct Limit {
    current: usize,
    ceiling: usize,
    healthy: usize,
    failed: bool,
}

impl Limit {
    pub(super) fn new(decoders: usize) -> Self {
        Self {
            current: decoders + 1,
            ceiling: 2 * decoders,
            healthy: 0,
            failed: false,
        }
    }

    pub(super) fn available(&mut self, engine: &Engine) -> usize {
        // A new selection, stalled stream or shrinking PCM buffer takes
        // priority. Keep one scan moving so the job cannot deadlock.
        if !engine.paused
            && (engine.reconnecting
                || engine.selection.is_some()
                || (engine.current.is_some()
                    && (!engine.playback.live()
                        || engine.playback.decoded() - engine.playback.played() < 0.5)))
        {
            self.current = 1;
            self.healthy = 0;
        }
        self.current
    }

    pub(super) fn completed(&mut self, elapsed: Duration, success: bool) {
        // An unavailable track alone says little about congestion. Back
        // off on consecutive failures or a scan using half its budget.
        if elapsed >= SCAN_BUDGET / 2 || (!success && self.failed) {
            self.current = (self.current / 2).max(1);
            self.healthy = 0;
        } else if success {
            self.healthy += 1;
            if self.healthy >= self.current {
                self.current = (self.current + 1).min(self.ceiling);
                self.healthy = 0;
            }
        } else {
            self.healthy = 0;
        }
        self.failed = !success;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn cancelling_a_sort_keeps_the_worker_exclusive_and_drops_stale_waiters() {
        let (entered, started) = tokio::sync::oneshot::channel();
        let (release, wait) = std::sync::mpsc::channel();
        let (stopped, cancelled) = tokio::sync::oneshot::channel();
        let first = tokio::spawn(rank(move |stop| {
            assert!(!stop());
            entered.send(()).unwrap();
            wait.recv_timeout(Duration::from_secs(5)).unwrap();
            stopped.send(stop()).unwrap();
        }));
        started.await.unwrap();
        first.abort();
        let _ = first.await;
        let (signal, mut observed) = tokio::sync::oneshot::channel();
        let mut stale = Box::pin(rank(move |_| signal.send(())));
        assert!(futures_util::poll!(&mut stale).is_pending());
        drop(stale);
        assert!(matches!(
            observed.try_recv(),
            Err(tokio::sync::oneshot::error::TryRecvError::Closed)
        ));
        release.send(()).unwrap();
        assert!(cancelled.await.unwrap());
        assert!(!rank(|stop| stop()).await.unwrap());
    }

    #[test]
    fn pipeline_grows_one_at_a_time_and_backs_off_on_slow_or_failed_lookups() {
        for slots in 2..=4 {
            let mut limit = Limit::new(slots);
            let fast = Duration::from_secs(2);
            assert_eq!(limit.current, slots + 1);
            for width in slots + 1..=2 * slots {
                for _ in 0..width {
                    assert_eq!(limit.current, width);
                    limit.completed(fast, true);
                }
            }
            assert_eq!(limit.current, 2 * slots);
            limit.completed(fast, false);
            assert_eq!(limit.current, 2 * slots);
            limit.completed(fast, false);
            assert_eq!(limit.current, slots);
            limit.completed(SCAN_BUDGET / 2, true);
            assert_eq!(limit.current, slots / 2);
            for _ in 0..10 {
                limit.completed(SCAN_BUDGET, false);
            }
            assert_eq!(limit.current, 1);
            limit.completed(fast, true);
            assert_eq!(limit.current, 2);
        }
    }

    #[tokio::test]
    async fn starting_playback_restricts_admission_until_output_recovers_or_pauses() {
        let dir = tempfile::tempdir().unwrap();
        let (app, _) = crate::App::new(dir.path());
        let mut engine = app.inner.lock();
        let mut limit = Limit::new(4);
        assert_eq!(limit.available(&engine), 5);
        let pid = engine.lib.active.clone();
        engine.lib.add(
            &pid,
            vec![serde_json::json!({"url":"https://example.test/starting"})],
        );
        engine.take_next();
        assert_eq!(limit.available(&engine), 1);
        limit.completed(Duration::from_secs(1), true);
        assert_eq!(limit.available(&engine), 1);
        engine.paused = true;
        limit.completed(Duration::from_secs(1), true);
        assert_eq!(limit.available(&engine), 2);
    }
}
