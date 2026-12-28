//! Pass a short B from A→B to B→C at the same decoder origin. A seek,
//! replacement cache object, duration change or different gain needs its own read.
use super::{AutoSource, Cached, Source, Weak, lane::Ticket};
use crate::media::CacheFile;
use std::{sync::Arc, time::Duration};
use tokio::time::{Instant, timeout_at};

fn source(file: Cached, gain: f64) -> Source {
    Source {
        track: file.track,
        local: Some(file.path),
        gain,
        expected: file.seconds,
    }
}

struct Ending {
    file: Weak<CacheFile>,
    gain: f64,
    expected: f64,
    duration: f64,
}

pub(super) struct Tail {
    ending: Ending,
    pcm: Vec<u8>,
}

impl Tail {
    pub(super) fn matches(&self, file: &Cached, gain: f64) -> bool {
        self.ending.file.as_ptr() == Arc::as_ptr(&file.path)
            && self.ending.gain == gain
            && self.ending.expected == file.seconds
    }
}

pub(super) async fn outgoing(ticket: &Ticket, file: Cached, gain: f64) -> Option<(Vec<u8>, f64)> {
    if let Some(tail) = ticket.take(&file, gain) {
        return Some((tail.pcm, tail.ending.duration));
    }
    read(file, gain, true).await
}

pub(super) async fn read(file: Cached, gain: f64, outgoing: bool) -> Option<(Vec<u8>, f64)> {
    let mut window = AutoSource::window(source(file, gain), outgoing, None).await?;
    Some((window.pcm.take_head(), window.source.expected))
}

pub(super) struct Head {
    pcm: Vec<u8>,
    len: usize,
    pub(super) span: f64,
    ending: Option<Ending>,
}

pub(super) struct Opening {
    window: AutoSource,
    identity: Weak<CacheFile>,
    expected: f64,
}

impl Opening {
    pub(super) async fn read(file: Cached, gain: f64) -> Option<Self> {
        let expected = file.seconds;
        let identity = Arc::downgrade(&file.path);
        let window = AutoSource::window(source(file, gain), false, None).await?;
        Some(Self {
            window,
            identity,
            expected,
        })
    }

    // The opening already passed validation. A stall while extending it
    // for the next pair can only forfeit reuse, never this pair's head.
    pub(super) async fn finish(self, ticket: &Ticket, key: &str, deadline: Instant) -> Head {
        let Self {
            mut window,
            identity,
            expected,
        } = self;
        let len = window.pcm.buffered_head().len();
        let now = Instant::now();
        let ending = if now < deadline && ticket.wants_ending(key) {
            let until = deadline.min(now + Duration::from_millis(150));
            timeout_at(until, window.shared_ending(expected))
                .await
                .ok()
                .flatten()
                .map(|duration| Ending {
                    file: identity,
                    gain: window.source.gain,
                    expected,
                    duration,
                })
        } else {
            None
        };
        Head {
            pcm: window.pcm.take_head(),
            len,
            span: window.source.expected,
            ending,
        }
    }
}

impl Head {
    pub(super) fn bytes(&self) -> &[u8] {
        &self.pcm[..self.len]
    }

    pub(super) fn pass(self, ticket: &Ticket) {
        if let Some(ending) = self.ending {
            ticket.share(Tail {
                ending,
                pcm: self.pcm,
            });
        }
    }
}
