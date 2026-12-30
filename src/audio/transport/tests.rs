use super::*;
use crate::audio::{OutputStreamTimestamp, StreamInstant};

const LEFT: i16 = 12000;
const RIGHT: i16 = -6000;

impl Playback {
    // Test the production callback, including counters and padding, without
    // opening a device, changing the system volume or contacting OBS.
    pub(crate) fn feed_stereo(&self, n: usize) {
        let pair = [LEFT.to_le_bytes(), RIGHT.to_le_bytes()].concat();
        self.buffers.lock().pcm.extend(pair.repeat(n));
    }

    pub(crate) fn callback(&self, n: usize, mirror: bool) -> Vec<i16> {
        let mut out = vec![123; 2 * n];
        self.render_output(
            &mut out,
            mirror,
            OutputStreamTimestamp {
                callback: StreamInstant::from_millis(0),
                playback: StreamInstant::from_millis(10),
            },
            &mut None,
        );
        out
    }

    #[cfg(windows)]
    pub(crate) fn test_bridge(&self, sender: crate::bridge::Sender) {
        self.buffers.lock().bridge = Some(sender);
    }
}

fn source() -> Playback {
    let p = Playback::new();
    p.volume(1., 1.);
    p.feed_stereo(1 + 3 * RAMP);
    assert_eq!(p.callback(1, false), [LEFT, RIGHT]);
    p
}

fn max_step(samples: &[i16]) -> i16 {
    samples
        .windows(2)
        .map(|w| (w[0] - w[1]).abs())
        .max()
        .unwrap()
}

#[test]
fn transport_reaches_silence_and_unity_without_eating_the_next_frame() {
    let before = source();
    before.park();
    let hard = [LEFT, before.callback(1, false)[0], LEFT];
    let p = source();
    assert!(p.begin_pause());
    assert!(!p.live());
    let mut left = vec![LEFT];
    let mut samples = 0;
    for n in [137, 128, 1, 1024, 512, 2048, 1024] {
        let block = p.callback(n, false);
        for pair in block.as_chunks::<2>().0 {
            assert_eq!(pair[1], -pair[0] / 2);
            left.push(pair[0]);
        }
        samples += n;
        assert_eq!(p.pause_ready(), samples >= RAMP);
    }
    assert_eq!(left[RAMP / 2], LEFT / 2);
    assert!(left.windows(2).all(|w| w[0] >= w[1]));
    assert!(left[RAMP..].iter().all(|v| *v == 0));
    assert_eq!(p.callback(441, false), vec![0; 882]);
    assert_eq!(p.played(), (1 + RAMP) as f64 / RATE as f64);
    assert_eq!(p.buffers.lock().pcm.len(), 2 * RAMP * FRAME);
    let cut = left.len();
    let next = p.successor();
    next.fade_in();
    assert_eq!(next.callback(512, false), vec![0; 1024]);
    next.volume(1., 1.);
    next.feed_stereo(RAMP + 1);
    left.extend(next.callback(RAMP + 1, false).into_iter().step_by(2));
    assert_eq!(left[cut], 0);
    assert_eq!(left[cut + RAMP / 2 - 1], LEFT / 2);
    assert_eq!(&left[cut + RAMP - 1..], &[LEFT, LEFT]);
    assert!(left[cut..].windows(2).all(|w| w[0] <= w[1]));
    eprintln!(
        "hard step {}, ramp step {}, {} frames each way",
        max_step(&hard),
        max_step(&left),
        RAMP
    );
    assert_eq!(max_step(&hard), LEFT);
    assert!(max_step(&left) <= 5);
}

#[test]
fn repeated_reversals_follow_the_same_envelope_and_preserve_the_output_sliders() {
    let p = source();
    p.volume(0.5, 0.25);
    let mut left = vec![LEFT / 2];
    for (down, up) in [(1764, 441), (882, 441), (1323, 3087)] {
        assert!(p.begin_pause());
        left.extend(p.callback(down, false).into_iter().step_by(2));
        assert!(p.reverse_pause());
        assert!(p.live());
        left.extend(p.callback(up, false).into_iter().step_by(2));
    }
    assert_eq!(left.last(), Some(&(LEFT / 2)));
    assert!(max_step(&left) <= 3);
    assert_eq!(p.buffers.lock().volume, [0.5, 0.25]);
    assert_eq!(p.inserted_silence(), 0);
    assert_eq!(p.played(), left.len() as f64 / RATE as f64);
}

#[test]
fn pause_on_the_first_resumed_block_keeps_the_decoder_for_a_fast_second_click() {
    let p = Playback::new();
    p.volume(1., 1.);
    p.fade_in();
    p.feed_stereo(3 * RAMP);
    let mut left = p
        .callback(441, false)
        .into_iter()
        .step_by(2)
        .collect::<Vec<_>>();
    assert!(p.begin_pause());
    left.extend(p.callback(882, false).into_iter().step_by(2));
    assert!(!p.pause_ready(), "a 20 ms reversal must keep this decoder");
    assert!(p.reverse_pause());
    left.extend(p.callback(RAMP, false).into_iter().step_by(2));
    assert!(max_step(&left) <= 5);
    assert_eq!(left.last(), Some(&LEFT));
    assert_eq!(p.inserted_silence(), 0);
    assert_eq!(p.played(), 0.13);
}

#[test]
fn short_release_counts_complete_source_frames_only() {
    let p = Playback::new();
    assert!(!p.begin_pause());
    p.feed_stereo(38);
    assert!(!p.begin_pause());
    p.callback(1, false);
    p.buffers.lock().pcm.extend([1, 2]);
    assert!(p.begin_pause());
    let out = p.callback(441, false);
    assert!(out[70] > 0);
    assert!(out[72..].iter().all(|s| *s == 0));
    assert_eq!(p.played(), 38. / RATE as f64);
    assert_eq!(p.buffers.lock().pcm.len(), 2);
    assert!(p.pause_ready());
}

#[test]
fn paused_stream_waits_for_the_delayed_mirror_and_never_credits_padding() {
    let p = source();
    p.require_stream();
    p.buffers.lock().mirror = Some(VecDeque::new());
    p.volume(1., 0.5);
    assert!(p.begin_pause());
    let own = p.callback(RAMP, false);
    assert!(!p.pause_ready());
    let mut copy = p.callback(441, true);
    assert_eq!(p.heard(), 0.01);
    assert!(!p.pause_ready());
    copy.extend(p.callback(RAMP - 441, true));
    assert_eq!(copy, own.iter().map(|v| v / 2).collect::<Vec<_>>());
    assert!(p.pause_ready());
    p.callback(441, true);
    assert_eq!(p.heard(), 0.1);
    assert_eq!(p.park().0, p.played());
}

#[tokio::test]
async fn pause_between_the_last_primary_and_mirror_callbacks_waits_for_delivery() {
    let p = Playback::new();
    p.require_stream();
    p.buffers.lock().mirror = Some(VecDeque::new());
    p.feed_stereo(441);
    p.callback(441, false);
    assert!(!p.at_end());
    assert!(p.begin_pause());
    assert!(!p.pause_ready());
    assert_eq!(p.heard(), 0.);
    time::timeout(Duration::from_millis(100), async {
        tokio::join!(p.wait_for_pause(), async {
            tokio::task::yield_now().await;
            p.callback(441, true);
        });
    })
    .await
    .unwrap();
    assert!(p.pause_ready());
    assert!(p.at_end());
    assert_eq!(p.park().0, 0.01);
    assert_eq!(p.heard(), 0.01);
}

#[tokio::test]
async fn stalled_output_cannot_advance_a_parked_request_or_block_another_command() {
    let p = source();
    p.require_stream();
    p.buffers.lock().mirror = Some(VecDeque::new());
    assert!(p.begin_pause());
    p.callback(441, false);
    p.callback(220, true);
    assert!(!p.pause_ready());
    p.buffers
        .lock()
        .transport
        .release
        .as_mut()
        .unwrap()
        .deadline = time::Instant::now();
    time::timeout(Duration::from_millis(100), p.wait_for_pause())
        .await
        .unwrap();
    assert!(p.pause_ready());
    assert_eq!(p.park().0, 221. / RATE as f64);
    assert_eq!(p.heard(), 220. / RATE as f64);
    assert!(p.callback(221, true).iter().all(|&s| s == 0));
    assert_eq!(p.resume_position(), 221. / RATE as f64);
    assert_eq!(p.heard(), 220. / RATE as f64);
}
