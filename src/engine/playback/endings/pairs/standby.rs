//! A failed file copy need not discard the opening already available to
//! playback. This preview never enters the verified playback plan cache.
use super::*;
use crate::audio::{LiveGain, crossfade::render_preview_with_cues};

struct Graph {
    file: Weak<crate::media::CacheFile>,
    gains: [Option<f64>; 2],
    prepared: Arc<PreparedPair>,
}

pub(super) struct Preview {
    key: Pair,
    epoch: u64,
    next: u64,
    track: Weak<crate::music::Track>,
    result: Arc<OnceLock<Graph>>,
    task: tokio::task::JoinHandle<()>,
    pub(super) alive: Arc<()>,
}

impl Drop for Preview {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Preview {
    pub(super) fn pending(&self) -> bool {
        self.result.get().is_none()
    }

    pub(super) fn matches(&self, key: &Pair, epoch: u64, next: &Entry) -> bool {
        self.epoch == epoch
            && self.next == next.id
            && self.key == *key
            && next
                .track()
                .is_some_and(|t| self.track.as_ptr() == Arc::as_ptr(t))
    }

    pub(super) fn start(
        key: Pair,
        epoch: u64,
        next: &Entry,
        lane: &Arc<lane::Lane>,
        cache: Arc<Cache>,
        state: tokio::sync::watch::Sender<()>,
    ) -> Option<Self> {
        let track = next.track()?;
        let (opening, span) = cache.standby_head(&key.keys[1], track)?;
        let result = Arc::new(OnceLock::new());
        let alive = Arc::new(());
        let ticket = lane.register(&alive, &key.keys[0], || false);
        let task = tokio::spawn({
            let key = key.clone();
            let result = result.clone();
            async move {
                let work = async {
                    let head = opening.await.ok()?;
                    let left = &key.keys[0];
                    drop(cache.preview_file(left).await?);
                    if key.normalize && !cache.ensure_cached_gain(left).await {
                        return None;
                    }
                    ticket.acquire().await;
                    let slot = cache.analysis_slot().await;
                    let gains = key.gain_options(&cache);
                    let copy = cache.file(left)?;
                    let file = Arc::downgrade(&copy.path);
                    let (tail, duration) = edge::outgoing(&ticket, copy, gains[0]?).await?;
                    drop(slot);
                    let hints = CueHints {
                        intro: key.intro,
                        outro: key.outro,
                        incoming_seconds: span,
                        reference: key.reference,
                        deep_entry: key.deep_entry,
                        ..Default::default()
                    };
                    tokio::task::spawn_blocking(move || {
                        let _permit = ticket;
                        let live = gains[1].is_none().then(LiveGain::default);
                        let plan = render_preview_with_cues(
                            &tail,
                            &head,
                            duration,
                            hints,
                            [None, live.as_ref()],
                            None,
                        )?;
                        let prepared = Arc::new(PreparedPair::new(plan, &tail, &head)?);
                        Some(Graph {
                            file,
                            gains,
                            prepared,
                        })
                    })
                    .await
                    .ok()?
                };
                if let Ok(Some(graph)) = tokio::time::timeout(Duration::from_secs(30), work).await {
                    let _ = result.set(graph);
                }
                let _ = state.send(());
            }
        });
        Some(Self {
            key,
            epoch,
            next: next.id,
            track: Arc::downgrade(track),
            result,
            task,
            alive,
        })
    }
}

impl Engine {
    pub(in crate::engine::playback) fn standby_preview(
        &self,
        next: &Entry,
        hints: CueHints,
    ) -> Option<Arc<PreparedPair>> {
        let preview = self.endings.1.standby.as_ref()?;
        let key = Pair::new(
            &self.current.as_ref()?.meta,
            &next.meta,
            hints,
            self.s["normalize"] == true,
        );
        let graph = preview.result.get()?;
        (preview.matches(&key, self.track_epoch, next)
            && self.cache.preview_failed(&key.keys[1])
            && key.gain_options(&self.cache) == graph.gains
            && Arc::as_ptr(&self.cache.file(&key.keys[0])?.path) == graph.file.as_ptr())
        .then(|| graph.prepared.clone())
    }
}
