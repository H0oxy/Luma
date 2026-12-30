//! A lease transfers both streams together. Only the engine's next Playback
//! can claim it. An idle callback emits silence and owns no playback state.
use super::*;

const IDLE: Duration = Duration::from_secs(3);
const STALE: Duration = Duration::from_secs(1);

struct Route {
    active: Option<Playback>,
    reusable: bool,
    seen: [Option<Instant>; 2],
    clock: clock::EndpointClock,
    // Only the primary endpoint can carry an unfinished local ramp
    // across a change of playback. No source frames or clocks follow it.
    rejoin: Option<[i16; 2]>,
}

impl Route {
    fn attach(&mut self, playback: &Playback, mirror: bool) -> bool {
        if self.active.is_some()
            || !self.reusable
            || self.seen[..=usize::from(mirror)]
                .iter()
                .any(|t| t.is_none_or(|t| t.elapsed() >= STALE))
        {
            return false;
        }
        if mirror {
            playback.buffers.lock().mirror = Some(VecDeque::with_capacity(MAX_LAG));
        }
        self.active = Some(playback.clone());
        true
    }

    fn render(&mut self, out: &mut [i16], mirror: bool, timestamp: OutputStreamTimestamp) {
        self.seen[usize::from(mirror)] = Some(Instant::now());
        if cfg!(windows) && !mirror {
            self.clock.observe(timestamp, out.len() / 2);
        }
        if let Some(playback) = &self.active {
            playback.render_output(out, mirror, timestamp, &mut self.rejoin);
        } else {
            out.fill(0);
            if !mirror && !out.is_empty() {
                self.rejoin = Some([0; 2]);
            }
        }
    }

    fn error(&mut self, mirror: bool, error: cpal::Error) {
        if matches!(error.kind(), ErrorKind::Xrun | ErrorKind::RealtimeDenied) {
            return;
        }
        // A system default change invalidates the device choice on the next
        // open but does not itself mean this track has failed.
        self.reusable = false;
        if error.kind() == ErrorKind::DeviceChanged {
            return;
        }
        if let Some(playback) = &self.active {
            let mut buf = playback.buffers.lock();
            if mirror {
                buf.mirror = None;
                buf.pending[1] = None;
                buf.warning = Some(crate::tr!(
                    "Устройство на стрим отключилось: {error}",
                    "Stream output disconnected: {error}"
                ));
            } else {
                // CPAL 0.18.2 also reports DeviceNotAvailable when there is
                // no replacement default. That notification has no backend
                // detail and the old endpoint may still drain.
                buf.retry_frame = if cfg!(windows)
                    && error.kind() == ErrorKind::DeviceNotAvailable
                    && error.message().is_some()
                    && buf.failure.is_none()
                {
                    // Pending can still point at an earlier callback when
                    // this one returned only silence.
                    self.seen[0]
                        .filter(|&seen| buf.last_frame.is_some_and(|last| last >= seen))
                        .and_then(|seen| self.clock.retry(&buf, seen.elapsed()))
                } else {
                    None
                };
                buf.failure = Some(error);
            }
            playback.consumed.notify_one();
        }
    }
}

pub(super) struct Devices {
    own: String,
    stream: String,
    route: Arc<Mutex<Route>>,
    _streams: Vec<Stream>,
}

impl Devices {
    // Both callbacks take this lock. The route switches between two complete
    // blocks without closing the device or dropping an already queued mirror.
    pub(super) fn transition(
        &self,
        current: &Playback,
        next: &Playback,
        swap: impl FnOnce(&mut Buffers, &mut Buffers) -> bool,
    ) -> bool {
        let mut route = self.route.lock();
        if !route.reusable
            || !route
                .active
                .as_ref()
                .is_some_and(|p| Arc::ptr_eq(&p.buffers, &current.buffers))
        {
            return false;
        }
        if !swap(&mut current.buffers.lock(), &mut next.buffers.lock()) {
            return false;
        }
        route.active = Some(next.clone());
        true
    }

    fn checkout(playback: &Playback, own: &str, stream: &str) -> Option<Arc<Self>> {
        let idle = playback.idle.as_ref()?;
        let devices = std::mem::take(&mut *idle.lock()).upgrade()?;
        if devices.own != own
            || devices.stream != stream
            || !devices.route.lock().attach(
                playback,
                !stream.is_empty() && stream != crate::bridge::AUDIO,
            )
        {
            return None;
        }
        Some(devices)
    }

    pub(super) fn open(
        playback: &Playback,
        own: &str,
        stream: &str,
        notice: &impl Fn(String),
    ) -> Result<Arc<Self>> {
        let cable = stream == crate::bridge::AUDIO;
        if cable {
            // A new playback gets a fresh stream cursor. It cannot inherit a
            // hardware mirror or count frames still waiting for the OBS mixer.
            let tx = crate::bridge::Sender::open();
            if tx.is_none() {
                let msg = crate::i18n::text(
                    "Нет связи с источником музыки в OBS",
                    "Cannot connect to the music source in OBS",
                );
                if playback.buffers.lock().stream_required {
                    bail!(StreamUnavailable(msg.into()))
                }
                notice(msg.into());
            }
            let mut buffers = playback.buffers.lock();
            buffers.reconnect_bridge = tx.is_none();
            buffers.bridge = tx;
        }
        if let Some(devices) = Self::checkout(playback, own, stream) {
            return Ok(devices);
        }
        let route = Arc::new(Mutex::new(Route {
            active: Some(playback.clone()),
            reusable: true,
            seen: [None; 2],
            clock: Default::default(),
            rejoin: None,
        }));
        let main = match device(own) {
            Ok(d) => d,
            Err(e) if !own.is_empty() => {
                route.lock().reusable = false;
                notice(crate::tr!(
                    "{e}, использую системное",
                    "{e}. Using the system default"
                ));
                device("")?
            }
            Err(e) => return Err(e),
        };
        let mut streams = vec![start(&route, main, false)?];
        if !stream.is_empty() && !cable {
            playback.buffers.lock().mirror = Some(VecDeque::with_capacity(MAX_LAG));
            match device(stream).and_then(|d| start(&route, d, true)) {
                Ok(s) => streams.push(s),
                Err(e) => {
                    route.lock().reusable = false;
                    playback.buffers.lock().mirror = None;
                    if playback.buffers.lock().stream_required {
                        bail!(StreamUnavailable(crate::tr!(
                            "Нет звука на стрим: {e}",
                            "No stream audio: {e}"
                        )));
                    }
                    notice(crate::tr!(
                        "Нет звука на стрим: {e}",
                        "No stream audio: {e}"
                    ));
                }
            }
        }
        Ok(Arc::new(Self {
            own: own.into(),
            stream: stream.into(),
            route,
            _streams: streams,
        }))
    }

    pub(super) fn release(self: Arc<Self>, playback: &Playback) {
        // Detach under the same short lock that covers a render. No CPAL
        // stream is opened, stopped, or dropped under this lock.
        self.route.lock().active = None;
        if let Some(idle) = &playback.idle
            && let Ok(runtime) = tokio::runtime::Handle::try_current()
        {
            *idle.lock() = Arc::downgrade(&self);
            // A timer holds the hardware, never the engine. A later checkout
            // owns another strong reference, so old timers cannot close it.
            let expires = time::Instant::now() + IDLE;
            runtime.spawn(async move {
                time::sleep_until(expires).await;
                // Closing a driver may wait for its callback thread.
                tokio::task::spawn_blocking(move || drop(self));
            });
        }
    }
}

fn start(route: &Arc<Mutex<Route>>, device: Device, mirror: bool) -> Result<Stream> {
    // WASAPI в общем режиме сам пересчитывает частоту под устройство.
    let config = StreamConfig {
        channels: 2,
        sample_rate: RATE as u32,
        buffer_size: cpal::BufferSize::Default,
    };
    let output = route.clone();
    let errors = route.clone();
    let stream = device.build_output_stream(
        config,
        move |out: &mut [i16], info| output.lock().render(out, mirror, info.timestamp()),
        move |e| errors.lock().error(mirror, e),
        None,
    )?;
    stream.play()?;
    Ok(stream)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    fn timed(route: &mut Route, frames: usize, callback: u64, playback: u64) {
        route.render(
            &mut vec![0; 2 * frames],
            false,
            OutputStreamTimestamp {
                callback: StreamInstant::from_millis(callback),
                playback: StreamInstant::from_millis(playback),
            },
        );
    }

    #[cfg(windows)]
    impl Playback {
        pub(crate) fn test_device_loss(&self, native: bool) -> anyhow::Error {
            let mut route = Route {
                active: Some(self.clone()),
                reusable: true,
                seen: [None; 2],
                clock: Default::default(),
                rejoin: None,
            };
            self.feed_stereo(4_851);
            timed(&mut route, 4_410, 0, 0);
            timed(&mut route, 441, 10, 100);
            let event = if native {
                DeviceError::with_message(ErrorKind::DeviceNotAvailable, "invalidated")
            } else {
                ErrorKind::DeviceNotAvailable.into()
            };
            route.error(false, event);
            Output {
                playback: self.clone(),
                devices: None,
                notice: Box::new(|_| unreachable!()),
            }
            .check()
            .unwrap_err()
        }
    }

    #[cfg(windows)]
    #[test]
    fn a_silent_callback_cannot_replay_a_previous_block() {
        let (p, out, route) = pair();
        {
            let mut b = p.buffers.lock();
            b.stream_required = false;
            b.mirror = None;
        }
        p.feed_stereo(4_410);
        let mut r = route.lock();
        // The second timestamp is slightly earlier than the predicted
        // end of the first block. The second buffer contains only zeros.
        timed(&mut r, 4_410, 0, 0);
        timed(&mut r, 441, 10, 99);
        r.error(
            false,
            DeviceError::with_message(ErrorKind::DeviceNotAvailable, "invalidated"),
        );
        let loss = out.check().unwrap_err();
        assert_eq!(p.local_retry_position(&loss), p.played());
    }

    #[cfg(windows)]
    #[test]
    fn a_continuing_route_cancels_the_loss_estimate() {
        let p = Playback::new();
        let message = p.test_device_loss(false);
        assert_eq!(p.local_retry_position(&message), p.played());
        let p = Playback::new();
        let loss = p.test_device_loss(true);
        assert!(p.local_retry_position(&loss) < p.played());
        let network = anyhow::anyhow!("timeout");
        assert_eq!(p.local_retry_position(&network), p.played());
        assert_eq!(p.successor().local_retry_position(&loss), 0.);
        p.callback(441, false);
        assert_eq!(p.local_retry_position(&loss), p.played());
    }

    fn pair() -> (Playback, Output, Arc<Mutex<Route>>) {
        let p = Playback::new().successor();
        p.volume(1., 1.);
        p.require_stream();
        p.buffers.lock().mirror = Some(VecDeque::new());
        let route = Arc::new(Mutex::new(Route {
            active: Some(p.clone()),
            reusable: true,
            seen: [Some(Instant::now()); 2],
            clock: Default::default(),
            rejoin: None,
        }));
        let devices = Devices {
            own: "main".into(),
            stream: "side".into(),
            route: route.clone(),
            _streams: Vec::new(),
        };
        let out = Output {
            playback: p.clone(),
            devices: Some(Arc::new(devices)),
            notice: Box::new(|e| panic!("{e}")),
        };
        (p, out, route)
    }

    fn render(route: &Mutex<Route>, mirror: bool) -> [i16; 2] {
        let mut block = [123; 2];
        route.lock().render(
            &mut block,
            mirror,
            OutputStreamTimestamp {
                callback: StreamInstant::ZERO,
                playback: StreamInstant::from_millis(100),
            },
        );
        block
    }

    #[tokio::test]
    async fn a_switch_recovers_from_the_last_local_frame_without_fading_the_stream() {
        use super::crossfade::Switch;

        for (gap, refill, phase) in [
            (44, 0, "direct"),
            (441, 0, "direct"),
            (44, 22, "direct"),
            (44, 0, "idle"),
            (44, 0, "warmup"),
            (44, 0, "play"),
            (0, 0, "direct"),
        ] {
            let (p, out, route) = pair();
            p.buffers.lock().broadcast_stream = true;
            p.feed_stereo(441);
            let mut last = [0; 2];
            for _ in 0..441 + gap {
                last = render(&route, false);
            }
            p.feed_stereo(RATE / 4);
            for _ in 0..refill {
                last = render(&route, false);
            }
            let fade = p
                .switch_fade(180, 60., None, Switch::Manual { allow_stream: true }, None)
                .unwrap();
            let next = p.successor();
            next.volume(1., 1.);
            next.require_stream();
            next.start_priority(Some(fade));
            drop(out);
            assert_eq!(render(&route, true), [0; 2]);
            if phase == "idle" {
                last = render(&route, false);
                assert_eq!(last, [0; 2]);
            }
            let _output = Output::open(next.clone(), "main", "side", |e| panic!("{e}")).unwrap();
            if matches!(phase, "warmup" | "play") {
                last = render(&route, false);
                assert_eq!(last, [0; 2]);
            }
            if phase == "play" {
                next.fade_in();
            }
            next.feed_stereo(441);
            let first = render(&route, false);
            for ch in 0..2 {
                assert!(last[ch].abs_diff(first[ch]) <= 5, "{last:?} to {first:?}");
            }
            assert_eq!(next.audible_seconds(), 0.);
            let stream = render(&route, true);
            let expected = if phase == "play" {
                [0; 2]
            } else {
                [12000, -6000]
            };
            assert_eq!(stream, expected);
            assert_eq!(next.audible_seconds(), 1. / RATE as f64);
            assert_eq!(next.underruns(), (0, 0));
        }
    }

    #[tokio::test]
    async fn handoff_waits_for_the_last_mirrored_frame_and_isolates_sessions() {
        let (p, mut out, route) = pair();
        out.write(&[100, 0, 100, 0]).await.unwrap();
        assert_eq!(render(&route, false), [100; 2]);
        {
            let mut end = std::pin::pin!(out.finish());
            assert!(futures_util::poll!(&mut end).is_pending());
            assert_eq!(render(&route, true), [100; 2]);
            assert!(matches!(
                futures_util::poll!(&mut end),
                std::task::Poll::Ready(Ok(()))
            ));
        }
        drop(out);
        assert_eq!(render(&route, false), [0; 2]);
        assert_eq!(render(&route, true), [0; 2]);
        let next = p.successor();
        next.volume(0.5, 0.25);
        next.require_stream();
        let mut out = Output::open(next.clone(), "main", "side", |e| panic!("{e}")).unwrap();
        assert!(Arc::ptr_eq(&out.devices.as_ref().unwrap().route, &route));
        assert_eq!(next.played(), 0.);
        assert_eq!(next.heard(), 0.);
        out.write(&[120, 0, 120, 0, 200, 0, 200, 0]).await.unwrap();
        assert_eq!(render(&route, false), [60; 2]);
        assert_eq!(render(&route, true), [30; 2]);
        drop(out);
        assert_eq!(render(&route, false), [0; 2]);
        assert_eq!(p.heard(), 1. / RATE as f64);
        assert_eq!(next.heard(), 1. / RATE as f64);
    }

    #[tokio::test]
    async fn changed_failed_or_stale_devices_cannot_be_reused() {
        for (own, side) in [("other", "side"), ("main", "")] {
            let (p, out, _) = pair();
            drop(out);
            assert!(Devices::checkout(&p.successor(), own, side).is_none());
        }
        for error in [ErrorKind::DeviceChanged, ErrorKind::DeviceNotAvailable] {
            let (p, out, route) = pair();
            drop(out);
            route.lock().error(true, error.into());
            assert!(Devices::checkout(&p.successor(), "main", "side").is_none());
            assert!(p.buffers.lock().warning.is_none());
        }
        let (p, out, route) = pair();
        drop(out);
        route.lock().seen[1] = Some(Instant::now() - STALE);
        assert!(Devices::checkout(&p.successor(), "main", "side").is_none());
    }

    #[tokio::test]
    #[ignore = "Checks the real three-second expiry time without an audio device."]
    async fn idle_device_lease_expires_without_another_command() {
        let (p, out, _) = pair();
        drop(out);
        let idle = p.idle.unwrap();
        assert!(idle.lock().upgrade().is_some());
        time::timeout(IDLE + Duration::from_secs(2), async {
            while idle.lock().upgrade().is_some() {
                time::sleep(Duration::from_millis(50)).await;
            }
        })
        .await
        .unwrap();
    }
}
