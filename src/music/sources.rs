//! Two complete audio renditions of one catalogue entry, never a new search.
use super::{Stream, Track, host, http, string};
use anyhow::Result;
use serde_json::Value;
use std::sync::atomic::{AtomicBool, Ordering};

pub struct Secondary {
    stream: Stream,
    preferred: AtomicBool,
}

fn restricted(f: &Value) -> bool {
    f["is_drm"] == true
        || f["has_drm"] == true
        || ["format_note", "format_id"].iter().any(|k| {
            let label = string(f, k).to_lowercase();
            [
                "preview",
                "sample",
                "descriptive",
                "audio description",
                "dubbed",
            ]
            .iter()
            .any(|s| label.contains(s))
        })
}

fn bitrate(format: &Value) -> f64 {
    format["abr"]
        .as_f64()
        .or_else(|| {
            (format["vcodec"] == "none")
                .then(|| format["tbr"].as_f64())
                .flatten()
        })
        .unwrap_or_default()
}

pub(super) fn secondary(info: &Value, primary: &Value) -> Option<Secondary> {
    if restricted(info) || restricted(primary) {
        return None;
    }
    let url = string(primary, "url");
    let origin = host(url);
    let min_rate = (bitrate(primary) * 0.7).max(96.);
    let stereo = primary["audio_channels"].as_u64().unwrap_or(2) >= 2;
    let candidate = info["formats"]
        .as_array()?
        .iter()
        .filter(|f| {
            let other = string(f, "url");
            let duration = f["duration"].as_f64().zip(info["duration"].as_f64());
            other != url
                && http(other)
                && f["vcodec"] == "none"
                && !matches!(string(f, "acodec"), "" | "none" | "unknown")
                && !restricted(f)
                && string(f, "language") == string(primary, "language")
                && !(stereo && f["audio_channels"] == 1)
                && bitrate(f) >= min_rate
                && duration.is_none_or(|(a, b)| (a - b).abs() <= 2.)
        })
        .max_by_key(|f| (host(string(f, "url")) != origin, bitrate(f) as u32))?;
    Some(Secondary {
        stream: Stream::from_format(candidate, info).ok()?,
        preferred: AtomicBool::new(false),
    })
}

// Wait for both failures. A different stream may still succeed, but a
// specific refusal must never disappear behind a retryable socket error.
fn open_error(primary: anyhow::Error, alternate: anyhow::Error) -> anyhow::Error {
    use super::Issue;
    let priority = |error: &anyhow::Error| match error.downcast_ref::<Issue>() {
        Some(Issue::ProxyAuth) => 6,
        Some(Issue::Certificate) => 5,
        Some(Issue::Dependency(_) | Issue::Proxy) => 4,
        _ if !super::can_retry(error) => 3,
        _ if Issue::youtube_audio(error).is_some() => 2,
        _ if super::connection_lost(error) => 1,
        _ => 0,
    };
    if priority(&alternate) > priority(&primary) {
        alternate
    } else {
        primary
    }
}

impl Track {
    pub fn streams(&self) -> (&Stream, Option<&Stream>) {
        match &self.secondary {
            Some(other) if other.preferred.load(Ordering::Relaxed) => {
                (&other.stream, Some(&self.audio))
            }
            Some(other) => (&self.audio, Some(&other.stream)),
            None => (&self.audio, None),
        }
    }

    // Only the first usable result wins. Dropping the other future also
    // drops its kill-on-drop child. A fast error never beats valid audio.
    pub async fn fastest<'a, T, F: Future<Output = Result<T>>>(
        &'a self,
        promotion: Option<tokio::sync::oneshot::Receiver<()>>,
        open: impl Fn(&'a Stream) -> F,
    ) -> Result<T> {
        let Some(other) = &self.secondary else {
            return open(&self.audio).await;
        };
        // A speculative CDN decoder can coexist with the recovery copy.
        // Race a second rendition only when playback claims this start.
        let preferred = promotion.is_some() && other.preferred.load(Ordering::Relaxed);
        let (first, second) = if preferred {
            (&other.stream, &self.audio)
        } else {
            (&self.audio, &other.stream)
        };
        let primary = open(first);
        tokio::pin!(primary);
        if let Some(promote) = promotion {
            tokio::select! {
                biased;
                result = &mut primary => return result,
                claimed = promote => claimed?,
            }
        }
        let alternate = open(second);
        tokio::pin!(alternate);
        let (won, result) = tokio::select! {
            biased;
            r = &mut primary => match r {
                Ok(v) => (false, v),
                Err(e) => (true, alternate.await.map_err(|other| open_error(e, other))?),
            },
            r = &mut alternate => match r {
                Ok(v) => (true, v),
                Err(other) => (false, primary.await.map_err(|e| open_error(e, other))?),
            }
        };
        other.preferred.store(won != preferred, Ordering::Relaxed);
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::music::parse_track;
    use serde_json::json;

    fn info() -> Value {
        let a = json!({"url":"https://one.test/a", "vcodec":"none","acodec":"opus",
            "language":"en","abr":150,"duration":201,"audio_channels":2});
        let mut b = a.clone();
        b["url"] = json!("https://two.test/b");
        json!({"duration":201,"requested_formats":[a],"formats":[a,b]})
    }

    #[test]
    fn only_a_comparable_rendition_of_the_same_recording_can_race() {
        let valid = info();
        assert!(parse_track(&valid, "").unwrap().secondary.is_some());
        for (k, v) in [
            ("language", json!("fr")),
            ("format_note", json!("Preview")),
            ("duration", json!(30)),
            ("audio_channels", json!(1)),
            ("is_drm", json!(true)),
            ("vcodec", json!("avc1")),
            ("abr", json!(48)),
            ("url", json!("file:///other")),
            ("url", json!("https://one.test/a")),
        ] {
            let mut bad = valid.clone();
            bad["formats"][1][k] = v;
            assert!(parse_track(&bad, "").unwrap().secondary.is_none(), "{k}");
        }
    }

    #[tokio::test]
    async fn two_failures_preserve_the_actionable_error_in_either_order() {
        use crate::music::Issue;
        let track = parse_track(&info(), "").unwrap();
        for issue in [
            Issue::ProxyAuth,
            Issue::Certificate,
            Issue::Proxy,
            Issue::YoutubeAudioRejected,
        ] {
            for primary in [false, true] {
                for late in [false, true] {
                    let error = track
                        .fastest(None, |stream| async move {
                            let specific = (stream.url == "https://one.test/a") == primary;
                            if late == specific {
                                tokio::task::yield_now().await;
                            }
                            Err::<(), _>(anyhow::Error::from(if specific {
                                issue
                            } else {
                                Issue::Network
                            }))
                        })
                        .await
                        .unwrap_err();
                    assert_eq!(error.downcast_ref::<Issue>(), Some(&issue));
                    assert!(!crate::music::can_retry(&error));
                }
            }
        }
    }

    #[tokio::test]
    async fn a_fast_error_cannot_win_and_the_cache_uses_the_winner() {
        let t = parse_track(&info(), "").unwrap();
        for winning in ["https://two.test/b", "https://one.test/a"] {
            let url = t
                .fastest(None, |s| async move {
                    anyhow::ensure!(s.url == winning, "unavailable");
                    tokio::task::yield_now().await;
                    Ok(s.url.clone())
                })
                .await
                .unwrap();
            assert_eq!(url, winning);
            assert_eq!(t.streams().0.url, winning);
        }
    }

    #[tokio::test]
    async fn a_speculative_open_races_a_second_format_only_after_promotion() {
        let track = parse_track(&info(), "").unwrap();
        let calls = std::cell::RefCell::new(Vec::new());
        let open = |stream: &Stream| {
            let url = stream.url.clone();
            calls.borrow_mut().push(url.clone());
            async move {
                if url.ends_with("/a") {
                    std::future::pending::<()>().await;
                }
                Ok(url)
            }
        };
        let (promote, start) = tokio::sync::oneshot::channel();
        let pending = track.fastest(Some(start), open);
        tokio::pin!(pending);
        assert!(futures_util::poll!(&mut pending).is_pending());
        assert_eq!(*calls.borrow(), ["https://one.test/a"]);
        promote.send(()).unwrap();
        assert_eq!(pending.await.unwrap(), "https://two.test/b");
        assert_eq!(
            *calls.borrow(),
            ["https://one.test/a", "https://two.test/b"]
        );
        // Losing a stale standby is not a request for another rendition.
        let cancelled = parse_track(&info(), "").unwrap();
        let (stop, start) = tokio::sync::oneshot::channel();
        let stale = cancelled.fastest(Some(start), open);
        tokio::pin!(stale);
        assert!(futures_util::poll!(&mut stale).is_pending());
        drop(stop);
        assert!(stale.await.is_err());
        assert_eq!(calls.borrow().len(), 3);
        // The known fast format alone suffices on a later standby.
        let (_hold, start) = tokio::sync::oneshot::channel();
        assert_eq!(
            track.fastest(Some(start), open).await.unwrap(),
            "https://two.test/b"
        );
        assert_eq!(calls.borrow().len(), 4);
        // A failed speculation must also release its slot before promotion.
        let (_hold, start) = tokio::sync::oneshot::channel();
        let failure = track.fastest(Some(start), |_| async {
            Err::<(), _>(super::super::Issue::RateLimit.into())
        });
        tokio::pin!(failure);
        assert!(futures_util::poll!(&mut failure).is_ready());
    }

    #[tokio::test]
    #[ignore = "Runs two loopback HTTP audio sources and FFmpeg without opening a device"]
    async fn first_decoded_frame_wins_over_the_slow_primary() {
        use axum::{Router, routing::get};
        use std::{
            sync::Arc,
            time::{Duration, Instant},
        };
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let app = Router::new().route(
            "/{name}",
            get(
                |axum::extract::Path(name): axum::extract::Path<String>| async move {
                    if name == "slow.wav" {
                        tokio::time::sleep(Duration::from_millis(450)).await;
                    }
                    let mut data = b"RIFF".to_vec();
                    data.extend((176400u32 + 36).to_le_bytes());
                    data.extend(b"WAVEfmt \x10\0\0\0\x01\0\x02\0");
                    data.extend(44100u32.to_le_bytes());
                    data.extend(176400u32.to_le_bytes());
                    data.extend(b"\x04\0\x10\0data");
                    data.extend(176400u32.to_le_bytes());
                    data.resize(176444, 0);
                    ([("content-type", "audio/wav")], data)
                },
            ),
        );
        let worker = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let mut sample = info();
        sample["requested_formats"][0]["url"] = json!(format!("{base}/slow.wav"));
        sample["formats"] = json!([]);
        for racing in [false, true] {
            if racing {
                let mut fast = sample["requested_formats"][0].clone();
                fast["url"] = json!(format!("{base}/fast.wav"));
                sample["formats"] = json!([fast]);
            }
            let track = Arc::new(parse_track(&sample, "").unwrap());
            let source = crate::media::Source {
                track: track.clone(),
                local: None,
                gain: 0.,
                expected: 1.,
            };
            let mut times = Vec::new();
            for _ in 0..5 {
                let start = Instant::now();
                let pcm = source.prepare(0.).await.unwrap();
                times.push(start.elapsed().as_millis());
                assert_eq!(track.streams().0.url.ends_with("/fast.wav"), racing);
                drop(pcm);
            }
            times.sort_unstable();
            println!("parallel={racing} first PCM p50={} ms {times:?}", times[2]);
        }
        worker.abort();
    }
}
