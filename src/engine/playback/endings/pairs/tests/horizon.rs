//! Offline queue observations. Readiness is distinct from file availability.
//! A deadline is a conservative budget estimate for the specified source
//! clocks. A missing duration propagates to all later deadlines.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    MissingFile,
    MissingGain,
    Pending,
    Current,
    Stale,
    Fallback,
}

fn waiting(key: &Pair, cache: &Cache) -> Option<State> {
    if key.keys.iter().any(|k| cache.file(k).is_none()) {
        return Some(State::MissingFile);
    }
    key.gains(cache).is_none().then_some(State::MissingGain)
}

fn state(job: &Job, cache: &Cache) -> State {
    if let Some(reason) = waiting(&job.key, cache) {
        return reason;
    }
    if let Some(ready) = job.result.get() {
        return if ready.valid(&job.key, cache) {
            State::Current
        } else {
            State::Stale
        };
    }
    if job.task.is_finished()
        && job
            .attempted
            .get()
            .is_some_and(|v| v.valid(&job.key, cache))
    {
        return State::Fallback;
    }
    State::Pending
}

pub(super) fn check_cached(e: &Engine, ready: bool) {
    let jobs = &e.endings.1.jobs;
    assert_eq!(jobs.len(), 5);
    for job in jobs {
        assert_eq!(
            state(job, &e.cache),
            if ready {
                State::Current
            } else {
                State::Pending
            }
        );
    }
    if !ready {
        let mut unknown = jobs[0].key.clone();
        unknown.normalize = true;
        assert_eq!(waiting(&unknown, &e.cache), Some(State::MissingGain));
    }
    if ready {
        for pair in jobs.windows(2) {
            let from = &pair[0].result.get().unwrap().prepared;
            let to = &pair[1].result.get().unwrap().prepared;
            assert_eq!(pair[0].key.keys[1], pair[1].key.keys[0]);
            let exit = to.plan.info["join"].as_f64().unwrap();
            assert!(
                from.required_head_seconds() < exit,
                "incoming recovery overlaps the next exit"
            );
        }
    }
}

pub(super) fn check_invalidated(e: &Engine) {
    let jobs = &e.endings.1.jobs;
    assert_eq!(
        jobs.iter()
            .filter(|j| state(j, &e.cache) == State::MissingFile)
            .count(),
        2
    );
    assert!(
        jobs.iter()
            .all(|j| matches!(state(j, &e.cache), State::Current | State::MissingFile))
    );
}

// The planner can read at most 41 seconds of an incoming recording.
// Take 46 seconds for the following outgoing reserve and one second
// for delivery. Count an incoming lead once, at the preceding join.
fn deadlines(position: f64, tracks: &[(Option<f64>, Option<f64>)]) -> Vec<Option<f64>> {
    let mut budget = Some(0.);
    let mut heard = position;
    tracks
        .iter()
        .map(|&(duration, next_offset)| {
            budget = budget
                .zip(duration)
                .filter(|(_, secs)| secs.is_finite() && *secs > 0.)
                .map(|(total, secs)| total + (secs - heard - 46.).max(0.));
            heard = next_offset.unwrap_or(41.);
            budget.map(|t| t - 1.)
        })
        .collect()
}

#[test]
fn deadlines_follow_seek_and_entry_without_guessing_an_unknown_end() {
    let source = [
        (Some(126.), Some(2.)),
        (Some(100.), None),
        (Some(131.), Some(0.)),
        (None, None),
        (Some(150.), None),
    ];
    assert_eq!(
        deadlines(0., &source),
        [Some(79.), Some(131.), Some(175.), None, None]
    );
    assert_eq!(
        deadlines(90., &source),
        [Some(-1.), Some(51.), Some(95.), None, None]
    );
    assert_eq!(deadlines(0., &[(Some(f64::NAN), None)]), [None]);
}

async fn drained(lane: &lane::Lane, expected: usize) {
    tokio::time::timeout(Duration::from_secs(3), async {
        while lane.activity() != (expected, 0, false) {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("obsolete registrations or audio survived cancellation");
}

#[tokio::test]
async fn repeated_lookahead_replacement_drops_old_waiters_and_keeps_orders() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = crate::App::new(dir.path());
    let row = |i: usize| json!({"url":format!("https://example.test/{i}"),"duration":120.});
    let (lane, pid) = {
        let mut e = app.inner.lock();
        let pid = e.lib.active.clone();
        e.lib.add(&pid, (0..48).map(row).collect());
        e.take_next();
        e.paused = false;
        e.s["crossfade_seconds"] = json!(5);
        e.s["orders_first"] = json!(false);
        (e.endings.1.lane.clone(), pid)
    };
    for pass in 0..96 {
        let n = 3 + pass % 3;
        let old = {
            let mut e = app.inner.lock();
            let old = e
                .endings
                .1
                .jobs
                .iter()
                .map(|job| Arc::downgrade(&job.alive))
                .collect::<Vec<_>>();
            e.lib.set_pos(&pid, 1 + (pass * 7) % 41);
            e.s["prefetch_count"] = json!(n);
            let next = e.lookahead();
            assert_eq!(next.len(), n);
            e.prepare_pairs(&next);
            let q = &e.endings.1;
            assert!(q.recent.is_empty());
            assert_eq!(q.jobs.len(), n);
            assert!(
                q.jobs
                    .iter()
                    .all(|job| state(job, &e.cache) == State::MissingFile)
            );
            old
        };
        assert!(old.iter().all(|id| id.strong_count() == 0));
        drained(&lane, n).await;
    }
    {
        let mut e = app.inner.lock();
        let mut request = e.entry(Origin::Order("protected".into()), row(100), String::new());
        request.meta["duration"] = json!(20.);
        let id = request.id;
        e.orders.push_back(request);
        let next = e.lookahead();
        assert_eq!(next[0].id, id);
        e.prepare_pairs(&next);
        assert_eq!(e.orders[0].id, id);
        assert_eq!(e.endings.1.jobs.len(), 3);
        e.orders.pop_front();
        let other = e.lib.create("Other", true, "");
        e.lib.add(&other, (50..53).map(row).collect());
        e.lib.set_pos(&other, 2);
        let next = e.lookahead();
        assert_eq!(next.len(), 3);
        assert_eq!(next[0].url(), "https://example.test/52");
        assert_eq!(next[1].url(), "https://example.test/50");
        e.prepare_pairs(&next);
        assert_eq!(e.endings.1.jobs.len(), 3);
    }
    drained(&lane, 3).await;
    {
        let mut e = app.inner.lock();
        e.paused = true;
        e.endings.pause();
        assert!(e.endings.1.jobs.is_empty());
    }
    drained(&lane, 0).await;
}
