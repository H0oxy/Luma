//! A queue-local mix keeps the decision and the graph, never a decoder.
//! Verify PCM again because a stream, seek or standby can decode differently.
use super::{FRAME, Plan, RATE, TransitionGraph};
use std::hash::{DefaultHasher, Hasher};

pub(crate) struct PreparedPair {
    pub(crate) plan: Plan,
    pub(crate) revision: u64,
    ends: [u64; 2],
}

fn fingerprint(bytes: &[u8]) -> u64 {
    let mut hash = DefaultHasher::new();
    hash.write(bytes);
    hash.finish()
}

impl PreparedPair {
    pub(crate) fn new(plan: Plan, tail: &[u8], head: &[u8]) -> Option<Self> {
        let ends = Self::check(&plan, tail, head)?;
        let revision = TransitionGraph::next_revision();
        Some(Self {
            plan,
            revision,
            ends,
        })
    }

    fn check(plan: &Plan, tail: &[u8], head: &[u8]) -> Option<[u64; 2]> {
        // Include the complete discarded sections and gain recovery.
        let at = tail.len().checked_sub((plan.target() + RATE / 2) * FRAME)?;
        let end = (plan.leading + plan.frames + plan.recovery) * FRAME;
        Some([fingerprint(&tail[at..]), fingerprint(head.get(..end)?)])
    }

    // A display-only projection of the existing plan. No PCM clone or DSP.
    pub(crate) fn display_exit(
        &self,
        duration: f64,
        segment: f64,
        incoming: f64,
    ) -> Option<(f64, f64, f64)> {
        let p = &self.plan;
        let join = p.info["join"].as_f64()?;
        let (target, cut) = p.exit_window();
        let end = join + target as f64 / RATE as f64;
        // The one-third music budget belongs to the original recording,
        // not to the playback position. A seek before the saved join
        // merely removes already played context. Keep the same half
        // second of PCM used by the fingerprint check at playback.
        let length = (duration * RATE as f64).round() as usize;
        let max = (duration.min(incoming) / 3. * RATE as f64) as usize;
        if !duration.is_finite()
            || !segment.is_finite()
            || !incoming.is_finite()
            || duration <= 0.
            || segment <= 0.
            || incoming <= 0.
            || (end - duration).abs() > 0.5
            || target + RATE / 2 > (segment * RATE as f64).round() as usize
            || p.frames.max(p.source_frames()) > max
            || p.source_frames() > length.saturating_sub(cut) / 3
        {
            return None;
        }
        Some((join, end, cut as f64 / RATE as f64))
    }

    // When seeking, revalidate the original budget and the actual
    // ending, rather than recalculating the overlap from a shorter segment.
    pub(crate) fn reuse_after_seek(
        &self,
        tail: &[u8],
        head: &[u8],
        duration: f64,
        incoming: f64,
    ) -> Option<Plan> {
        self.display_exit(
            duration,
            tail.len() as f64 / (FRAME * RATE) as f64,
            incoming,
        )?;
        let length = (duration * RATE as f64).round() as usize;
        let max = (duration.min(incoming) / 3. * RATE as f64) as usize;
        self.reuse(tail, head, max, length)
    }

    pub(crate) fn required_head_seconds(&self) -> f64 {
        (self.plan.leading + self.plan.frames + self.plan.recovery) as f64 / RATE as f64
    }

    pub(crate) fn for_click(
        &self,
        tail: &[u8],
        head: &[u8],
        duration: f64,
        incoming: f64,
    ) -> Option<Plan> {
        let join = self.plan.info["join"].as_f64()?;
        let length = (duration * RATE as f64).round() as usize;
        if ((duration - join) * RATE as f64).round() as usize != self.plan.target() {
            return None;
        }
        let max = (duration.min(incoming) / 3. * RATE as f64) as usize;
        self.reuse(tail, head, max, length)
    }

    pub(crate) fn reuse(
        &self,
        tail: &[u8],
        head: &[u8],
        max: usize,
        length: usize,
    ) -> Option<Plan> {
        let p = &self.plan;
        if p.frames.max(p.source_frames()) > max
            || p.source_frames() > length.saturating_sub(p.trailing) / 3
            || self.ends != Self::check(p, tail, head)?
        {
            return None;
        }
        Some(p.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_seek_before_the_saved_exit_keeps_the_original_long_outro() {
        let mut plan = Plan::plain((5.3 * RATE as f64).round() as usize).unwrap();
        plan.trailing = (14.9 * RATE as f64).round() as usize;
        let duration = 198.;
        let join = duration - plan.target() as f64 / RATE as f64;
        plan.info["join"] = join.into();
        let tail = vec![1; 29 * RATE * FRAME];
        let head = vec![2; 12 * RATE * FRAME];
        let ready = PreparedPair::new(plan, &tail, &head).unwrap();
        assert_eq!(ready.display_exit(duration, 25., 180.).unwrap().0, join);
        assert!(ready.display_exit(duration, 20., 180.).is_none());
        assert!(ready.display_exit(duration + 2., 25., 180.).is_none());
        assert!(ready.display_exit(duration, 25., 10.).is_none());
        // The exact same ending after the seek is still available.
        let tail = &tail[4 * RATE * FRAME..];
        assert!(
            ready
                .reuse_after_seek(tail, &head, duration, 180.)
                .is_some()
        );
        assert!(
            ready
                .reuse_after_seek(&tail[5 * RATE * FRAME..], &head, duration, 180.)
                .is_none()
        );
        let mut changed = tail.to_vec();
        let n = changed.len() - 1;
        changed[n] ^= 1;
        assert!(
            ready
                .reuse_after_seek(&changed, &head, duration, 180.)
                .is_none()
        );
    }

    #[test]
    fn shorter_budget_seek_stall_or_changed_samples_reject_the_plan() {
        let mut plan = Plan::plain(RATE).unwrap();
        plan.leading = RATE / 2;
        plan.trailing = RATE;
        plan.recovery = RATE / 4;
        let mut tail = vec![1; 4 * FRAME * RATE];
        let mut head = vec![3; 3 * FRAME * RATE];
        let ready = PreparedPair::new(plan, &tail, &head).unwrap();
        let valid = |a: &[u8], b: &[u8]| ready.reuse(a, b, RATE, 5 * RATE).is_some();
        assert!(valid(&tail[FRAME * RATE..], &head));
        assert!(ready.reuse(&tail, &head, RATE - 1, 5 * RATE).is_none());
        assert!(ready.reuse(&tail, &head, RATE, 3 * RATE).is_none());
        assert!(!valid(&tail[FRAME * RATE * 2..], &head));
        assert!(!valid(&tail, &head[..FRAME * RATE * 3 / 2]));
        head[0] ^= 1;
        assert!(!valid(&tail, &head));
        head[0] ^= 1;
        tail[3 * FRAME * RATE] ^= 1;
        assert!(!valid(&tail, &head));
    }
}
