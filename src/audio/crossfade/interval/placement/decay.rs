//! Test a longer natural decay after restoring a full incoming opening.
//! The hold and power releases keep the same clock and incoming automation.
#[cfg(test)]
use super::{FRAME, HOP, Landing, Plan, energy, percentile, preroll};
use super::{average, db};

#[cfg(test)]
pub(in crate::audio::crossfade) struct Decay {
    edge: Landing,
    last: usize,
    accent: Option<usize>,
}

// Separate groups of renewed high-frequency activity from one broad hit.
pub(super) fn echo(power: &[f64], release: usize) -> Option<usize> {
    let high: Vec<_> = power.windows(10).map(|w| db(average(w))).collect();
    let mut groups = 0;
    let mut previous = None;
    let mut peak = (0, 0.);
    for i in release.max(10)..high.len() {
        let rise = high[i] - high[i - 10];
        if high[i] < -52. || rise < 5. {
            continue;
        }
        if previous.is_none_or(|t| i > t + 10) {
            groups += 1;
            peak = (i, rise);
        } else if rise > peak.1 {
            peak = (i, rise);
        }
        previous = Some(i);
    }
    (groups >= 2 && peak.0 > release + 30).then_some(peak.0)
}

#[cfg(test)]
fn extent(levels: &[f64], release: usize, finish: usize) -> Option<usize> {
    // The energy array is indexed by the start of each 100 ms window.
    // Report its center, but do not test trailing silence beyond that window.
    let active = levels.iter().rposition(|&x| x > -36.)?;
    let last = active + 5;
    if last < release + 50 || last + 20 < finish || last > release + 400 {
        return None;
    }
    let body = percentile(
        levels.get(release.saturating_sub(400)..release.checked_sub(20)?)?,
        0.75,
    )?;
    // A break followed by another foreground event needs a new phrase
    // analysis. A continuous declining resonance can use a longer release.
    if levels[release..=active].iter().any(|&v| v < -50.)
        || levels[release + 20..=active].iter().any(|&v| v > body - 5.)
    {
        return None;
    }
    Some(last)
}

#[cfg(test)]
impl Decay {
    pub(in crate::audio::crossfade) fn locate(
        edge: Landing,
        base: &Plan,
        pcm: &[u8],
    ) -> Option<Self> {
        let levels: Vec<_> = energy(pcm).windows(10).map(|w| db(average(w))).collect();
        let release = edge.end / HOP;
        let last = extent(&levels, release, edge.finish / HOP)?;
        let stop = (last + 80)
            .min(pcm.len() / FRAME / HOP)
            .min((edge.join + base.frames) / HOP);
        if stop < last + 30 || stop * HOP <= edge.finish {
            return None;
        }
        Some(Self {
            edge: Landing {
                finish: stop * HOP,
                ..edge
            },
            last: last * HOP,
            accent: echo(&preroll::detail(pcm), release).map(|i| i * HOP),
        })
    }

    pub(in crate::audio::crossfade) fn variant(
        &self,
        base: &Plan,
        len: usize,
        name: &str,
    ) -> Option<Plan> {
        let mut edge = self.edge;
        match name {
            "hold_tail" => edge.end = self.last,
            "power_tail" => {}
            "after_echo" => {
                let peak = self.accent?;
                edge.end = self.last.max(peak + 12 * HOP);
                edge.join = (peak + 14 * HOP).checked_sub(edge.first)?;
                if edge.join < self.edge.join + 15 * HOP
                    || edge.join + 35 * HOP > edge.finish
                    || edge.end + 20 * HOP > edge.finish
                {
                    return None;
                }
            }
            _ => return None,
        }
        let mut p = edge.intro(base, len, "short_intro")?;
        if name == "power_tail" {
            // Existing smoothstep in power, with a shallower early decline.
            for row in &mut p.curve {
                row[0] = row[0].max(0.).sqrt();
            }
        }
        p.info["volume_mode"] = name.into();
        p.info["last_decay_frame"] = self.last.into();
        p.info["last_echo_frame"] = self.accent.into();
        Some(p)
    }
}

#[test]
fn keep_a_continuous_decay_but_decline_a_late_return_or_foreground() {
    let mut trace = [vec![-15.; 500], vec![-28.; 190], vec![-60.; 110]].concat();
    assert_eq!(extent(&trace, 500, 640), Some(694));
    assert_eq!(extent(&trace[..690], 500, 640), Some(694));
    assert!(extent(&trace, 500, 725).is_none());
    trace[600] = -54.;
    assert!(extent(&trace, 500, 640).is_none());
    trace[600] = -16.;
    assert!(extent(&trace, 500, 640).is_none());
    assert!(extent(&[-80.; 80], 20, 40).is_none());
    let mut highs = vec![1e-8; 250];
    highs[95..109].fill(0.001);
    assert!(echo(&highs, 60).is_none());
    highs[160..170].fill(0.001);
    assert!(echo(&highs, 60).unwrap().abs_diff(160) <= 1);
}

#[test]
fn decay_profiles_preserve_the_incoming_ramp_and_keep_echo_evidence_separate() {
    let base = Plan::plain(5 * super::RATE).unwrap();
    let len = 900 * HOP;
    let d = Decay {
        edge: Landing {
            end: 500 * HOP,
            first: 50 * HOP,
            lead: 0,
            finish: 770 * HOP,
            join: 455 * HOP,
            pulse: None,
            lift: None,
            pickup: 0,
        },
        last: 690 * HOP,
        accent: None,
    };
    let a = d.variant(&base, len, "hold_tail").unwrap();
    let b = d.variant(&base, len, "power_tail").unwrap();
    assert_eq!((a.trailing, a.frames), (b.trailing, b.frames));
    assert_eq!(a.curve.len(), b.curve.len());
    for (x, y) in a.curve.iter().zip(&b.curve) {
        assert_eq!(x[1..], y[1..]);
        assert!((0.0..=1.0).contains(&y[0]));
    }
    assert!(b.curve.windows(2).all(|w| w[0][0] >= w[1][0]));
    assert!(d.variant(&base, len, "after_echo").is_none());
    let delayed = Decay {
        accent: Some(675 * HOP),
        ..d
    };
    let c = delayed.variant(&base, len, "after_echo").unwrap();
    assert_eq!(len - c.target() + 50 * HOP, 689 * HOP);
    assert_eq!(a.trailing, c.trailing);
}
