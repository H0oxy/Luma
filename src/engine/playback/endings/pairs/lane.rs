//! Order the single worker by queue position, independent of the order
//! in which the runtime polls the individual file/gain waiters.
use parking_lot::Mutex;
use std::sync::{Arc, Weak};
use tokio::sync::Notify;

#[derive(Default)]
pub(super) struct Lane {
    entries: Mutex<Vec<Entry>>,
    changed: Notify,
    // At most one completed, zero-seek window. Never an open decoder.
    tail: Mutex<Option<super::edge::Tail>>,
    #[cfg(test)]
    pub(super) reused: std::sync::atomic::AtomicUsize,
}

struct Entry {
    job: Weak<()>,
    from: String,
    available: Box<dyn Fn() -> bool + Send + Sync>,
    recheck: Arc<Notify>,
    running: bool,
}

pub(super) struct Ticket {
    lane: Arc<Lane>,
    job: Weak<()>,
    recheck: Arc<Notify>,
}

impl Lane {
    #[cfg(test)]
    pub(super) fn activity(&self) -> (usize, usize, bool) {
        let entries = self.entries.lock();
        (
            entries.len(),
            entries.iter().filter(|e| e.running).count(),
            self.tail.lock().is_some(),
        )
    }

    // Register before spawning. A fully cached first edge must have a
    // place even when the last future is polled first.
    pub(super) fn register(
        self: &Arc<Self>,
        job: &Arc<()>,
        from: &str,
        available: impl Fn() -> bool + Send + Sync + 'static,
    ) -> Ticket {
        let job = Arc::downgrade(job);
        let recheck = Arc::new(Notify::new());
        self.entries.lock().push(Entry {
            job: job.clone(),
            from: from.to_owned(),
            available: Box::new(available),
            recheck: recheck.clone(),
            running: false,
        });
        Ticket {
            lane: self.clone(),
            job,
            recheck,
        }
    }

    pub(super) fn reorder<'a>(&self, order: impl Iterator<Item = &'a Arc<()>> + Clone) {
        let rank = |e: &Entry| {
            order
                .clone()
                .position(|id| Arc::as_ptr(id) == e.job.as_ptr())
                .unwrap_or(usize::MAX)
        };
        let mut entries = self.entries.lock();
        if entries.is_sorted_by_key(rank) {
            return;
        }
        entries.sort_by_key(rank);
        drop(entries);
        self.changed.notify_waiters();
    }
}

impl Ticket {
    pub(super) fn wants_ending(&self, key: &str) -> bool {
        self.lane
            .entries
            .lock()
            .iter()
            .any(|e| !e.running && e.from == key && e.job.strong_count() > 0 && (e.available)())
    }

    pub(super) fn share(&self, tail: super::edge::Tail) {
        *self.lane.tail.lock() = Some(tail);
    }

    pub(super) fn take(&self, file: &super::Cached, gain: f64) -> Option<super::edge::Tail> {
        let tail = self.lane.tail.lock().take()?;
        if !tail.matches(file, gain) {
            return None;
        }
        #[cfg(test)]
        self.lane
            .reused
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Some(tail)
    }

    pub(super) async fn recheck(&self) {
        self.recheck.notified().await;
    }

    pub(super) fn defer(&self) {
        let mut entries = self.lane.entries.lock();
        let entry = entries
            .iter_mut()
            .find(|e| e.job.ptr_eq(&self.job))
            .unwrap();
        entry.running = false;
        drop(entries);
        self.lane.changed.notify_waiters();
    }

    // The same ticket checks its position again when a shared analysis
    // slot opens. A decoder or blocking render that started keeps the lane.
    pub(super) fn claim(&self) -> bool {
        let mut entries = self.lane.entries.lock();
        if entries
            .iter()
            .any(|e| e.running && !e.job.ptr_eq(&self.job))
        {
            return false;
        }
        let index = entries
            .iter()
            .position(|e| e.job.ptr_eq(&self.job))
            .unwrap();
        if let Some(first) = entries[..index]
            .iter()
            .find(|e| e.job.strong_count() > 0 && (e.available)())
        {
            // B can unblock A→B and B→C at once. Wake the earlier waiter
            // even if its file is evicted before the next poll.
            first.recheck.notify_one();
            return false;
        }
        entries[index].running = true;
        true
    }

    pub(super) async fn acquire(&self) {
        loop {
            let changed = self.lane.changed.notified();
            if self.claim() {
                return;
            }
            changed.await;
        }
    }
}

impl Drop for Ticket {
    fn drop(&mut self) {
        let mut entries = self.lane.entries.lock();
        entries.retain(|e| !e.job.ptr_eq(&self.job));
        if entries.is_empty() {
            self.lane.tail.lock().take();
        }
        drop(entries);
        self.lane.changed.notify_waiters();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::task::{Context, Waker};

    fn ready(ticket: &Ticket) -> bool {
        let mut cx = Context::from_waker(Waker::noop());
        std::pin::pin!(ticket.acquire()).poll(&mut cx).is_ready()
    }

    #[test]
    fn ready_earlier_edge_wins_even_when_polled_last() {
        let lane = Arc::new(Lane::default());
        let jobs = std::array::from_fn::<_, 5, _>(|_| Arc::new(()));
        let mut tickets = jobs.each_ref().map(|j| Some(lane.register(j, "", || true)));
        for i in 0..5 {
            for other in tickets[i + 1..].iter().rev().flatten() {
                assert!(!ready(other));
            }
            assert!(ready(tickets[i].as_ref().unwrap()));
            tickets[i] = None;
        }
        assert!(lane.entries.lock().is_empty());
    }

    #[test]
    fn missing_file_or_gain_does_not_hold_the_lane() {
        let lane = Arc::new(Lane::default());
        let [a, b, c] = std::array::from_fn(|_| Arc::new(()));
        use std::sync::atomic::{AtomicBool, Ordering};
        let present = Arc::new(AtomicBool::new(false));
        let copy = present.clone();
        let waiting = lane.register(&a, "a", move || copy.load(Ordering::SeqCst));
        let cached = lane.register(&b, "b", || true);
        let after = lane.register(&c, "c", || true);
        assert!(ready(&cached));
        assert!(!cached.wants_ending("a"));
        assert!(!cached.wants_ending("b"));
        assert!(cached.wants_ending("c"));
        present.store(true, Ordering::SeqCst);
        drop(cached);
        assert!(!ready(&after));
        let mut cx = Context::from_waker(Waker::noop());
        assert!(std::pin::pin!(waiting.recheck()).poll(&mut cx).is_ready());
        assert!(ready(&waiting));
        // Eviction between readiness and obtaining an analysis slot.
        present.store(false, Ordering::SeqCst);
        waiting.defer();
        assert!(ready(&after));
        drop(after);
        present.store(true, Ordering::SeqCst);
        assert!(ready(&waiting));
    }

    #[test]
    fn insertion_and_cancelled_render_keep_exactly_one_worker() {
        let lane = Arc::new(Lane::default());
        let [a, b, c, d] = std::array::from_fn(|_| Arc::new(()));
        let rendering = lane.register(&a, "", || true);
        let previous = lane.register(&b, "", || true);
        let kept = lane.register(&c, "", || true);
        assert!(ready(&rendering));
        let inserted = lane.register(&d, "", || true);
        lane.reorder([&d, &c].into_iter());
        drop(a);
        drop(b);
        assert!(!ready(&inserted));
        drop(rendering);
        assert!(!ready(&kept));
        assert!(ready(&inserted));
        drop(inserted);
        assert!(ready(&kept));
        drop(previous);
    }

    #[test]
    fn cancellation_wakes_already_waiting_successor() {
        use std::{
            sync::atomic::{AtomicBool, Ordering},
            task::Wake,
        };
        #[derive(Default)]
        struct Signal(AtomicBool);
        impl Wake for Signal {
            fn wake(self: Arc<Self>) {
                self.0.store(true, Ordering::SeqCst);
            }
        }
        let lane = Arc::new(Lane::default());
        let [a, b] = std::array::from_fn(|_| Arc::new(()));
        let first = lane.register(&a, "", || true);
        let next = lane.register(&b, "", || true);
        let signal = Arc::new(Signal::default());
        let waker = Waker::from(signal.clone());
        let mut cx = Context::from_waker(&waker);
        let mut acquire = std::pin::pin!(next.acquire());
        assert!(acquire.as_mut().poll(&mut cx).is_pending());
        drop(first);
        assert!(signal.0.load(Ordering::SeqCst));
        assert!(acquire.poll(&mut cx).is_ready());
    }
}
