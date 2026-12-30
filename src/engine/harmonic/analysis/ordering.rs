//! A directed path: a quiet ending can fit a loud opening differently
//! from the same two songs in reverse. Keep the first song as the anchor.
use super::Profile;

const WINDOW: usize = 7;
const TAIL: usize = 24;
const BREAKS: usize = 64;
const CACHE_ROWS: usize = 1024;
// Bound the extra full routes independently of the swap search.
const ROUTE_LIMIT: usize = 64;

// All passes compare the same directed joins. This cache belongs to one
// immutable snapshot, so a newer measurement can never reuse an old score.
struct Costs<'a> {
    rows: &'a [Profile],
    slots: &'a [usize],
    width: usize,
    stop: &'a dyn Fn() -> bool,
    edges: Vec<std::cell::Cell<f32>>,
}

impl<'a> Costs<'a> {
    #[cfg(test)]
    fn new(rows: &'a [Profile]) -> Self {
        Self::indexed(rows, &[])
    }

    fn indexed(rows: &'a [Profile], slots: &'a [usize]) -> Self {
        // Bound the directed matrix to 4 MiB. Sparse albums only need
        // columns for measured occurrences, even beyond the cache limit.
        let width = if slots.is_empty() {
            rows.len()
        } else {
            slots.len()
        };
        let len = width.saturating_mul(width).min(CACHE_ROWS * CACHE_ROWS);
        Self {
            rows,
            slots,
            width,
            stop: &|| false,
            edges: vec![std::cell::Cell::new(f32::NAN); len],
        }
    }

    fn edge(&self, a: usize, b: usize) -> f32 {
        self.compare(a, b, f32::INFINITY)
    }

    fn compare(&self, a: usize, b: usize, limit: f32) -> f32 {
        let slot = self.edges.get(a * self.width + b);
        if let Some(slot) = slot {
            let saved = slot.get();
            if !saved.is_nan() {
                return saved;
            }
        }
        let score = self[a].penalty_with_limit(&self[b], limit);
        // A discarded greedy candidate might still be needed by another pass.
        if let Some(slot) = slot
            && score.is_finite()
        {
            slot.set(score);
        }
        score
    }
}

impl std::ops::Index<usize> for Costs<'_> {
    type Output = Profile;
    fn index(&self, i: usize) -> &Profile {
        &self.rows[if self.slots.is_empty() {
            i
        } else {
            self.slots[i]
        }]
    }
}

pub(super) fn optimize(
    order: &mut [usize],
    profiles: &[Profile],
    full: bool,
    stop: &dyn Fn() -> bool,
) {
    if order.len() < 3 {
        return;
    }
    // Map compact positions back to real rows without cloning profiles.
    // Keep dense lists in place and preserve occurrence order for ties.
    let sparse = order.len() < profiles.len()
        && (profiles.len() > CACHE_ROWS || profiles.len() > 2 * order.len());
    let mut slots = Vec::new();
    if sparse {
        slots = order.to_vec();
        for (i, id) in order.iter_mut().enumerate() {
            *id = i;
        }
    }
    let costs = Costs {
        stop,
        ..Costs::indexed(profiles, &slots)
    };
    if fit_route(order, &costs) == 2 && !stop() {
        revisit_opening(order, &costs, full);
    }
    if sparse {
        for id in order {
            *id = slots[*id];
        }
    }
}

fn fit_route(order: &mut [usize], profiles: &Costs<'_>) -> usize {
    let mut previous = order.to_vec();
    let fixed = greedy(order, profiles);
    if (profiles.stop)() {
        return fixed;
    }
    improve(order, profiles, fixed);
    // A saved mix can already have good transitions far apart in the
    // greedy route. Improve its own neighborhoods too, and keep the
    // cheaper complete route. Ties leave the saved sequence intact.
    if order != previous && !(profiles.stop)() {
        improve(&mut previous, profiles, fixed);
        if !(profiles.stop)() && cost(&previous, profiles) <= cost(order, profiles) {
            order.copy_from_slice(&previous);
        }
    }
    if (profiles.stop)() {
        return fixed;
    }
    revise_joins(order, profiles, fixed);
    if (profiles.stop)() {
        return fixed;
    }
    tempo_routes(order, profiles, fixed);
    // On long routes fewer than half the joins can enter one boundary
    // search. Give the newly exposed neighborhoods one more pass.
    if order.len() > 2 * BREAKS {
        improve(order, profiles, fixed);
        revise_joins(order, profiles, fixed);
    }
    // Try exchanging complete, distant runs after the original route has
    // converged. The interior of each run, including its direction, is fixed.
    for _ in 0..8 {
        if (profiles.stop)() || !trade_runs(order, profiles, fixed) {
            break;
        }
    }
    fixed
}

// A perfect first join can leave no good exit from song two. Try the
// existing directed solver once, including the first fixed right neighbor.
// The selected song stays first. Keep close openings and reject any new
// worst jump, even if the remaining links could compensate for it.
fn revisit_opening(order: &mut [usize], profiles: &Costs<'_>, full: bool) {
    // When the whole list fits, the final row can move too. Do not solve
    // an awkward opening by moving the problem to last → first.
    let wraps = full && order.len() <= WINDOW + 1;
    let n = order.len().min(WINDOW + 2);
    let prefix = &mut order[..n];
    let mut trial = [0; WINDOW + 2];
    let trial = &mut trial[..n];
    trial.copy_from_slice(prefix);
    refine(trial, profiles, 1, n.min(WINDOW + 1));
    let worst = |path: &[usize]| {
        path.windows(2)
            .map(|w| profiles.edge(w[0], w[1]))
            .fold(0., f32::max)
    };
    if trial[1] != prefix[1]
        && profiles.edge(trial[0], trial[1]) <= profiles.edge(prefix[0], prefix[1]).max(0.5)
        && (!wraps
            || profiles.edge(trial[n - 1], trial[0]) <= profiles.edge(prefix[n - 1], prefix[0]))
        && cost(trial, profiles) < cost(prefix, profiles)
        && worst(trial) <= worst(prefix)
    {
        prefix.copy_from_slice(trial);
    }
}

fn revise_joins(order: &mut [usize], profiles: &Costs<'_>, fixed: usize) {
    if (profiles.stop)() {
        return;
    }
    exchange(order, profiles, fixed);
    if reconnect(order, profiles, fixed) {
        // Revisit local choices at the newly adjacent boundaries.
        improve(order, profiles, fixed);
    }
}

// Compare both directions around one octave at the end of the fixed
// opening. Seed from track tempo, then score actual outgoing/incoming
// edges. Keep equal profiles in their current relative order.
fn tempo_routes(order: &mut [usize], profiles: &Costs<'_>, fixed: usize) {
    if order.len() <= fixed + WINDOW || order.len() > ROUTE_LIMIT {
        return;
    }
    let folded = |id: usize| {
        let p = profiles[id];
        let bpm = p.bpm.or_else(|| p.head?.bpm).or_else(|| p.tail?.bpm)?;
        // A left shift to the top bit maps b, 2b and 4b to one key.
        bpm.checked_shl(bpm.leading_zeros())
    };
    let Some(anchor) = order[fixed - 1..].iter().find_map(|&id| folded(id)) else {
        return;
    };
    let mut best = cost(order, profiles);
    for up in [true, false] {
        let mut trial = order.to_vec();
        trial[fixed..].sort_by_key(|&id| {
            folded(id).map_or(u32::MAX, |t| {
                if up {
                    t.wrapping_sub(anchor)
                } else {
                    anchor.wrapping_sub(t)
                }
            })
        });
        improve(&mut trial, profiles, fixed);
        revise_joins(&mut trial, profiles, fixed);
        let score = cost(&trial, profiles);
        if score < best {
            // Take the first remaining copy of each requested profile.
            for i in fixed..order.len() {
                let j = (i..order.len())
                    .find(|&j| profiles[order[j]] == profiles[trial[i]])
                    .unwrap();
                order[i..=j].rotate_right(1);
            }
            best = score;
        }
    }
}

// Two remote songs may each belong in the other's slot. Moving either
// alone can make both neighborhoods worse. Check the four directed
// joins together, preserving the anchor and the order on equal costs.
fn exchange(order: &mut [usize], profiles: &Costs<'_>, fixed: usize) {
    let at = |order: &[usize], slot: usize, id: usize| {
        let before = f64::from(profiles.edge(order[slot - 1], id));
        let after = order
            .get(slot + 1)
            .map_or(0., |&j| f64::from(profiles.edge(id, j)));
        before + after
    };
    let mut gaps: Vec<_> = (fixed..order.len())
        .map(|i| (i, at(order, i, order[i])))
        .collect();
    let rank = |x: &(usize, f64), y: &(usize, f64)| y.1.total_cmp(&x.1).then(x.0.cmp(&y.0));
    if gaps.len() > TAIL {
        gaps.select_nth_unstable_by(TAIL, rank);
        gaps.truncate(TAIL);
    }
    gaps.sort_unstable_by(rank);
    for (i, _) in gaps {
        if (profiles.stop)() {
            return;
        }
        let old = at(order, i, order[i]);
        let mut gain = 0.;
        let mut best = i;
        for j in fixed..order.len() {
            // Adjacent slots share a join. Window refinement handles them.
            if i.abs_diff(j) < 2 || profiles[order[i]] == profiles[order[j]] {
                continue;
            }
            let saving =
                old + at(order, j, order[j]) - at(order, i, order[j]) - at(order, j, order[i]);
            if saving > gain {
                gain = saving;
                best = j;
            }
        }
        order.swap(i, best);
    }
}

// Evaluate directed connections between the weakest joins. The last
// column represents the end of the playlist and has no successor cost.
type Links = [[f64; BREAKS + 1]; BREAKS + 1];

fn boundaries(order: &[usize], profiles: &Costs<'_>, fixed: usize) -> (Vec<usize>, Links) {
    let mut gaps: Vec<_> = (fixed..order.len())
        .map(|i| (i, profiles.edge(order[i - 1], order[i])))
        .collect();
    if gaps.len() > BREAKS {
        gaps.select_nth_unstable_by(BREAKS, |a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        gaps.truncate(BREAKS);
    }
    let mut cuts: Vec<_> = gaps.into_iter().map(|g| g.0).collect();
    cuts.sort_unstable();
    cuts.push(order.len());
    let mut edges = [[0.; BREAKS + 1]; BREAKS + 1];
    for (i, &from) in cuts.iter().enumerate() {
        let song = order[from - 1];
        for (j, &to) in cuts[..cuts.len() - 1].iter().enumerate() {
            edges[i][j] = f64::from(profiles.edge(song, order[to]));
        }
    }
    (cuts, edges)
}

// Swap [a,b) and [c,d) without reversing the intervening tracks.
// For fixed b,c the gains from crossing a,c and b,d are independent.
// Grow the best left prefix and right suffix to check all four cuts in
// quadratic time. Neither exchange may introduce a worse peak mismatch.
fn trade_runs(order: &mut [usize], profiles: &Costs<'_>, fixed: usize) -> bool {
    if order.len() <= fixed + WINDOW {
        return false;
    }
    let (cuts, edges) = boundaries(order, profiles, fixed);
    // A lower harmonic cost alone cannot justify a new six-decibel step
    // across the two measured edges.
    let jump = |from: usize, to: usize| {
        let out = profiles[order[cuts[from] - 1]].tail;
        let input = order.get(cuts[to]).and_then(|&id| profiles[id].head);
        usize::from(
            out.zip(input)
                .is_some_and(|(x, y)| x.level.abs_diff(y.level) >= 6),
        )
    };
    let gain = |i: usize, j: usize| {
        let old = [edges[i][i], edges[j][j]];
        let new = [edges[i][j], edges[j][i]];
        if new[0].max(new[1]) > old[0].max(old[1])
            || jump(i, j) + jump(j, i) > jump(i, i) + jump(j, j)
        {
            return f64::NEG_INFINITY;
        }
        old[0] + old[1] - new[0] - new[1]
    };
    let n = cuts.len();
    let mut left = [(f64::NEG_INFINITY, 0); BREAKS + 1];
    let mut best = 0.;
    let mut swap = None;
    for b in 1..n - 2 {
        let mut right = (f64::NEG_INFINITY, 0);
        for c in (b + 1..n - 1).rev() {
            let first = gain(b - 1, c);
            if first > left[c].0 {
                left[c] = (first, b - 1);
            }
            let last = gain(b, c + 1);
            if last > right.0 {
                right = (last, c + 1);
            }
            let saving = left[c].0 + right.0;
            if saving > best {
                best = saving;
                swap = Some([cuts[left[c].1], cuts[b], cuts[c], cuts[right.1]]);
            }
        }
    }
    let Some([a, b, c, d]) = swap else {
        return false;
    };
    order[a..d].rotate_right(d - c);
    order[a + d - c..d].rotate_left(b - a);
    true
}

fn reconnect(order: &mut [usize], profiles: &Costs<'_>, fixed: usize) -> bool {
    for pass in 0..TAIL {
        if (profiles.stop)() {
            return false;
        }
        let (gaps, edges) = boundaries(order, profiles, fixed);
        let mut saving = 0.;
        let mut best = None;
        for a in 0..gaps.len() {
            for b in a + 1..gaps.len() {
                for c in b + 1..gaps.len() {
                    let old = edges[a][a] + edges[b][b] + edges[c][c];
                    let new = edges[a][b] + edges[c][a] + edges[b][c];
                    if old - new > saving {
                        saving = old - new;
                        best = Some((gaps[a], gaps[b], gaps[c]));
                    }
                }
            }
        }
        let Some((a, b, c)) = best else {
            return pass > 0;
        };
        order[a..c].rotate_left(b - a);
    }
    true
}

fn cost(order: &[usize], profiles: &Costs<'_>) -> f64 {
    order
        .windows(2)
        .map(|w| f64::from(profiles.edge(w[0], w[1])))
        .sum()
}

fn improve(order: &mut [usize], profiles: &Costs<'_>, fixed: usize) {
    if order.len() <= fixed + 1 {
        return;
    }
    // Greedy selection can strand a song at the end, far from its best
    // neighbors. Try every earlier gap for the last few songs first.
    for at in (fixed + 1).max(order.len().saturating_sub(TAIL))..order.len() {
        if (profiles.stop)() {
            return;
        }
        reinsert(order, profiles, fixed, at);
    }
    // Overlap windows so a previous boundary can change. Each pass
    // includes both outside connections, so the total cannot increase.
    let mut start = fixed;
    loop {
        if (profiles.stop)() {
            return;
        }
        let end = (start + WINDOW).min(order.len());
        refine(order, profiles, start, end);
        if end == order.len() {
            break;
        }
        start = (start + WINDOW / 2).min(order.len() - WINDOW);
    }
    // A hard change in the middle may be many windows from a better fit.
    // Bound the extra full-list searches even when most cues are uncertain.
    let mut gaps: Vec<_> = (fixed + 1..order.len())
        .filter_map(|i| {
            let penalty = profiles.edge(order[i - 1], order[i]);
            (penalty > 3.).then_some((i, penalty))
        })
        .collect();
    gaps.sort_by(|a, b| b.1.total_cmp(&a.1));
    gaps.truncate(TAIL);
    // Moving a song earlier leaves subsequent indices intact.
    gaps.sort_by_key(|g| g.0);
    for (at, _) in gaps {
        if (profiles.stop)() {
            return;
        }
        reinsert(order, profiles, fixed, at);
    }
}

fn greedy(order: &mut [usize], profiles: &Costs<'_>) -> usize {
    let mut fixed = 1;
    for at in 1..order.len() {
        // Check once per choice, never inside the pairwise comparison.
        if (profiles.stop)() {
            break;
        }
        let from = profiles[order[at - 1]];
        // Legacy rows have fixed penalties for missing measurements.
        // For separate edge measurements only zero is a safe lower bound.
        let minimum = if from.tail.is_none() && from.head.is_none() {
            from.penalty(&Profile {
                intro: from.outro,
                ..from
            })
        } else {
            0.
        };
        let mut best = at;
        let mut score = f32::INFINITY;
        for (i, &id) in order.iter().enumerate().skip(at) {
            let penalty = profiles.compare(order[at - 1], id, score);
            if penalty < score {
                best = i;
                score = penalty;
                if score == minimum {
                    break;
                }
            }
        }
        // Keep an exact match or a closely compatible opening pair.
        if at == 1 && (score == minimum || score <= 0.5) {
            fixed = 2;
        }
        order[at..=best].rotate_right(1);
    }
    fixed
}

fn reinsert(order: &mut [usize], profiles: &Costs<'_>, fixed: usize, at: usize) {
    let song = order[at];
    let extra = |before: usize, after: Option<usize>| {
        f64::from(profiles.edge(before, song))
            + after.map_or(0., |next| {
                f64::from(profiles.edge(song, next)) - f64::from(profiles.edge(before, next))
            })
    };
    let mut cost = extra(order[at - 1], order.get(at + 1).copied());
    let mut best = at;
    for slot in (fixed..at).rev() {
        let next = order[slot];
        if profiles[song] == profiles[next] {
            break; // Do not jump ahead of an equivalent song.
        }
        let candidate = extra(order[slot - 1], Some(next));
        if candidate < cost {
            best = slot;
            cost = candidate;
        }
    }
    order[best..=at].rotate_right(1);
}

fn members(mut mask: usize) -> impl Iterator<Item = usize> {
    std::iter::from_fn(move || {
        if mask == 0 {
            return None;
        }
        let index = mask.trailing_zeros() as usize;
        mask &= mask - 1;
        Some(index)
    })
}

fn refine(order: &mut [usize], profiles: &Costs<'_>, start: usize, end: usize) {
    let n = end - start;
    let mut ids = [0; WINDOW];
    ids[..n].copy_from_slice(&order[start..end]);
    let mut edge = [[0.; WINDOW]; WINDOW];
    // cost[mask][i] is the cheapest way from song i through all remaining
    // songs in mask to the fixed song just outside the window (if any).
    let mut cost = [[0.; WINDOW]; 1 << WINDOW];
    for i in 0..n {
        let song = ids[i];
        if let Some(&next) = order.get(end) {
            cost[0][i] = f64::from(profiles.edge(song, next));
        }
        for j in 0..n {
            edge[i][j] = f64::from(profiles.edge(song, ids[j]));
        }
    }
    let mut remaining = (1 << n) - 1;
    for mask in 1..remaining {
        for i in members(remaining ^ mask) {
            let mut best = f64::INFINITY;
            for j in members(mask) {
                best = best.min(edge[i][j] + cost[mask ^ (1 << j)][j]);
            }
            cost[mask][i] = best;
        }
    }
    // Enumerate in current playlist order to keep ties stable.
    let mut previous = order[start - 1];
    for slot in &mut order[start..end] {
        let total =
            |j: usize| f64::from(profiles.edge(previous, ids[j])) + cost[remaining ^ (1 << j)][j];
        let best = members(remaining)
            .min_by(|&a, &b| total(a).total_cmp(&total(b)))
            .unwrap();
        *slot = ids[best];
        previous = *slot;
        remaining ^= 1 << best;
    }
}

#[cfg(test)]
mod tests {
    use super::super::EdgeProfile;
    use super::*;

    fn optimize(order: &mut [usize], profiles: &[Profile], full: bool) {
        super::optimize(order, profiles, full, &|| false)
    }

    fn song(intro: u16, outro: u16) -> Profile {
        Profile {
            bpm: Some(120),
            key: Some((8, 'A')),
            intro: Some(intro),
            outro: Some(outro),
            ..Profile::default()
        }
    }

    fn total(order: &[usize], profiles: &[Profile]) -> f32 {
        order
            .windows(2)
            .map(|w| profiles[w[0]].penalty(&profiles[w[1]]))
            .sum()
    }

    #[test]
    fn matching_the_energy_exchange_breaks_a_tie_on_tempo_key_and_average_level() {
        use crate::audio::crossfade::preview;
        // All three summaries are identical. The first song drops at
        // the swap, so only the active entrance will fill that gap.
        let edge = |tail: bool, quiet: bool| {
            let levels: Vec<_> = (0..560)
                .map(|i| {
                    let part = if tail { i >= 360 } else { i < 200 };
                    let gain = if part && quiet { 0.25 } else { 1. };
                    gain * if i % 50 == 10 { 10000. } else { 1200. }
                })
                .collect();
            let (bpm, shape) = preview::measure(&levels, &[0.; 560], &[0.; 560], tail, 10000.);
            assert_eq!(bpm, Some(120));
            EdgeProfile {
                bpm,
                key: Some((8, 'A')),
                level: 8,
                bass: 45,
                shape: Some(shape),
                spectrum: None,
            }
        };
        let mut profiles = [song(0, 0); 3];
        profiles[0].tail = Some(edge(true, true));
        profiles[1].head = Some(edge(false, true));
        profiles[2].head = Some(edge(false, false));
        let mut order = [0, 1, 2];
        optimize(&mut order, &profiles, true);
        assert_eq!(order, [0, 2, 1]);
    }

    #[test]
    fn a_better_saved_route_can_outweigh_an_exact_opening_match() {
        let profiles = [song(0, 0), song(1, 0), song(0, 90)];
        let mut order = [0, 1, 2];
        let mut baseline = order;
        greedy(&mut baseline, &Costs::new(&profiles));
        assert_eq!(baseline, [0, 2, 1]);
        optimize(&mut order, &profiles, true);
        assert_eq!(order, [0, 1, 2]);
    }

    #[test]
    fn a_three_song_playlist_can_trade_a_perfect_first_join_for_two_close_ones() {
        let profiles = [song(90, 0), song(0, 90), song(9, 0)];
        let mut order = [0, 1, 2];
        optimize(&mut order, &profiles, true);
        assert_eq!(order, [0, 2, 1]);
    }

    #[test]
    fn a_close_opening_avoids_stranding_the_second_song_without_an_exit() {
        let profiles = [song(90, 0), song(0, 90), song(9, 10), song(10, 0)];
        let mut order = [0, 1, 2, 3];
        let mut local = order;
        assert_eq!(greedy(&mut local, &Costs::new(&profiles)), 2);
        assert_eq!(local[1], 1);
        optimize(&mut order, &profiles, true);
        assert_eq!(order, [0, 2, 3, 1]);
        assert!(total(&order, &profiles) < total(&local, &profiles));
        // With no compatible alternative, even a difficult later jump
        // does not justify replacing the opening by an abrupt one.
        let far = [song(0, 0), song(0, 90), song(30, 31), song(31, 0)];
        optimize(&mut local, &far, true);
        assert_eq!(local[..2], [0, 1]);
    }

    #[test]
    fn tied_endings_prefer_the_better_return_only_for_a_complete_album() {
        let edge = |level| EdgeProfile {
            level,
            bpm: Some(120),
            key: Some((8, 'A')),
            bass: 45,
            shape: None,
            spectrum: None,
        };
        let profiles = [(2, 2), (2, 8), (8, 2), (8, 14)].map(|(head, tail)| Profile {
            head: Some(edge(head)),
            tail: Some(edge(tail)),
            ..song(0, 0)
        });
        let mut rows = ["a", "b", "c", "d", "other"].map(|url| serde_json::json!({"url":url}));
        let arrange = |tracks: &[serde_json::Value]| {
            super::super::arrange_from_slots(
                tracks,
                &profiles,
                &crate::store::track_keys(&tracks[..4]),
                None,
                &|| false,
            )
            .unwrap()
            .1
        };
        let partial = arrange(&rows);
        let album = arrange(&rows[..4]);
        // Both directions end with the same 0, 0, 6 dB steps. Returning
        // to the opening from the fourth track would add a 12 dB step.
        assert_eq!(partial, [0, 1, 2, 3]);
        assert_eq!(album, [0, 1, 3, 2]);
        assert_eq!(total(&album, &profiles), total(&partial, &profiles));
        let back = |order: &[usize]| profiles[order[3]].penalty(&profiles[order[0]]);
        assert!(back(&album) < back(&partial));
        rows[0]["artist"] = "One".into();
        rows[2]["artist"] = "One".into();
        assert_eq!(arrange(&rows[..4]), partial);
        rows[2]["artist"] = "Two".into();
        rows[3]["url"] = rows[1]["url"].clone();
        assert_eq!(arrange(&rows[..4]), partial);
    }

    #[test]
    fn opening_and_loop_must_not_pair_two_occurrences_of_the_same_recording() {
        let tracks: Vec<_> = [
            "https://youtu.be/00000000001",
            "b",
            "https://www.youtube.com/watch?v=00000000001",
            "d",
        ]
        .into_iter()
        .enumerate()
        .map(|(i, url)| serde_json::json!({"url":url,"row_id":i.to_string()}))
        .collect();
        for profiles in [
            [song(0, 0), song(0, 90), song(0, 0), song(9, 90)],
            [song(0, 90), song(100, 0), song(0, 90), song(101, 100)],
        ] {
            let (mixed, slots) = super::super::arrange(&tracks, &profiles).unwrap();
            assert_eq!(slots[0], 0);
            assert_eq!(slots[2], 2);
            assert_eq!(mixed[2]["row_id"], "2");
            let legacy: Vec<_> = tracks
                .iter()
                .map(|t| serde_json::json!({"url":t["url"]}))
                .collect();
            let (_, slots) = super::super::arrange(&legacy, &profiles).unwrap();
            assert_eq!(slots[2], 2);
        }
    }

    #[test]
    fn the_new_opening_must_not_move_the_bad_join_to_the_loop_boundary() {
        let profiles = [song(0, 0), song(0, 90), song(9, 10), song(10, 0)];
        let mut order = [0, 1, 2, 3];
        optimize(&mut order, &profiles, true);
        assert_eq!(order, [0, 1, 2, 3]);
        optimize(&mut order, &profiles, false);
        assert_eq!(order, [0, 2, 3, 1]);
    }

    #[test]
    fn a_slightly_worse_entrance_avoids_a_large_jump_later() {
        let profiles = [
            song(0, 0),
            song(0, 0),
            song(0, 90),
            song(1, 10),
            song(10, 0),
        ];
        let mut order = [0, 1, 2, 3, 4];
        let mut baseline = order;
        greedy(&mut baseline, &Costs::new(&profiles));
        optimize(&mut order, &profiles, true);
        assert_eq!(order, [0, 1, 3, 4, 2]);
        assert!(total(&order, &profiles) < total(&baseline, &profiles) * 0.1);
    }

    #[test]
    fn the_last_song_can_move_to_the_beginning_across_many_windows() {
        let mut profiles = vec![song(0, 0), song(0, 0)];
        profiles.extend((0..24).map(|i| song(4 * i, 4 * i + 4)));
        profiles.push(song(1, 0));
        let mut order: Vec<_> = (0..profiles.len()).collect();
        optimize(&mut order, &profiles, true);
        assert!(order.into_iter().eq([0, 1, 26].into_iter().chain(2..26)));
    }

    #[test]
    fn distant_runs_trade_places_without_reversing_the_directed_joins() {
        let mut profiles = vec![song(0, 0), song(0, 0)];
        let runs = (10..28).chain(0..10).chain(28..36);
        profiles.extend(runs.map(|i| song(i, i + 1)));
        let mut order: Vec<_> = (0..profiles.len()).collect();
        assert!(reconnect(&mut order, &Costs::new(&profiles), 2));
        assert_eq!(total(&order, &profiles), 0.);
        let expected = (0..2).chain(20..30).chain(2..20).chain(30..38);
        assert!(order.into_iter().eq(expected));
    }

    #[test]
    fn four_seams_repair_two_distant_runs_without_changing_their_interiors() {
        let profiles: Vec<_> = (0..23).map(|i| song(i, i + 1)).collect();
        let mut order: Vec<_> = (0..3)
            .chain(14..20)
            .chain(6..14)
            .chain(3..6)
            .chain(20..23)
            .collect();
        assert!(trade_runs(&mut order, &Costs::new(&profiles), 2));
        assert!(order.iter().copied().eq(0..23));
        assert!(!trade_runs(&mut order, &Costs::new(&profiles), 2));
    }

    #[test]
    fn exchange_repairs_two_remote_slots_without_touching_the_opening() {
        let profiles: Vec<_> = (0..32).map(|i| song(i, i + 1)).collect();
        let mut order: Vec<_> = (0..profiles.len()).collect();
        order.swap(5, 24);
        exchange(&mut order, &Costs::new(&profiles), 2);
        assert!(order.iter().copied().eq(0..32));
    }

    #[test]
    fn a_fully_tied_window_keeps_original_sparse_indices() {
        let profiles = [song(2, 4); 32];
        let mut order = [0, 3, 8, 10, 11, 12, 14, 15, 17, 18, 19, 20, 25, 30];
        let original = order;
        optimize(&mut order, &profiles, true);
        assert_eq!(order, original);
    }

    #[test]
    fn octave_routes_preserve_the_fixed_prefix_and_equal_recordings() {
        let mut profiles = synthetic_profiles(12_345_678);
        profiles[2] = profiles[0];
        profiles[8] = profiles[12];
        profiles[28] = profiles[12];
        let mut order: Vec<_> = (0..60).step_by(2).collect();
        order[2..].reverse();
        let before = order.clone();
        tempo_routes(&mut order, &Costs::new(&profiles), 2);
        assert!(cost(&order, &Costs::new(&profiles)) < cost(&before, &Costs::new(&profiles)));
        assert_eq!(&order[..2], &before[..2]);
        assert!(
            order
                .iter()
                .copied()
                .filter(|id| [8, 12, 28].contains(id))
                .eq([28, 12, 8])
        );
        order.sort_unstable();
        assert!(order.into_iter().eq((0..60).step_by(2)));
    }

    #[test]
    fn extra_tempo_routes_skip_long_lists_and_unmeasured_tempos() {
        let profiles = synthetic_profiles(12_345_678);
        let mut order: Vec<_> = (0..=ROUTE_LIMIT).collect();
        let original = order.clone();
        tempo_routes(&mut order, &Costs::new(&profiles), 1);
        assert_eq!(order, original);
        let mut unmeasured = profiles;
        for p in &mut unmeasured {
            p.bpm = None;
            p.head.as_mut().unwrap().bpm = None;
            p.tail.as_mut().unwrap().bpm = None;
        }
        tempo_routes(&mut order[..ROUTE_LIMIT], &Costs::new(&unmeasured), 1);
        assert_eq!(order, original);
    }

    #[test]
    fn cancellation_keeps_unvisited_pairs_out_of_the_score_cache() {
        let rows = synthetic_profiles(47);
        let rows = &rows[..48];
        let mut order: Vec<_> = (0..rows.len()).collect();
        let started = std::cell::Cell::new(false);
        let stop = || started.replace(true);
        let costs = Costs {
            stop: &stop,
            ..Costs::new(rows)
        };
        let fixed = greedy(&mut order, &costs);
        assert!(
            costs.edges[..rows.len()]
                .iter()
                .any(|e| e.get().is_finite())
        );
        improve(&mut order, &costs, fixed);
        revise_joins(&mut order, &costs, fixed);
        assert!(costs.edges[rows.len()..].iter().all(|e| e.get().is_nan()));
    }

    fn synthetic_profiles(mut seed: u32) -> Vec<Profile> {
        // Deterministic profiles with small changes in tempo and occasional
        // key changes from the opening to the ending of a recording.
        let mut draw = |n: u32| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            ((u64::from(seed) * u64::from(n)) >> 32) as u32
        };
        (0..424)
            .map(|_| {
                let bpm = 85 + draw(75);
                let key = draw(12) as u8;
                let mode = if draw(2) == 0 { 'A' } else { 'B' };
                let opening = bpm + draw(3) - 1;
                let ending = bpm + draw(3) - 1;
                let shift = match draw(8) {
                    0 => 11,
                    1 => 1,
                    _ => 0,
                };
                let intro = Some(draw(30) as u16);
                let outro = Some(draw(30) as u16);
                let levels = [draw(10) as u8, draw(10) as u8];
                let head = EdgeProfile {
                    bpm: Some(opening),
                    key: Some((key + 1, mode)),
                    level: levels[0],
                    bass: draw(60) as u8,
                    shape: None,
                    spectrum: None,
                };
                let tail = EdgeProfile {
                    bpm: Some(ending),
                    key: Some(((key + shift) % 12 + 1, mode)),
                    level: levels[1],
                    bass: draw(60) as u8,
                    shape: None,
                    spectrum: None,
                };
                Profile {
                    bpm: Some(bpm),
                    key: head.key,
                    intro,
                    outro,
                    head: Some(head),
                    tail: Some(tail),
                    ..Profile::default()
                }
            })
            .collect()
    }

    #[test]
    fn one_extra_row_keeps_the_bounded_cache_and_exact_uncached_joins() {
        let n = CACHE_ROWS + 1;
        let mut rows = vec![song(30, 60); n];
        rows[0] = song(10, 5);
        rows[1] = song(100, 25);
        let prices = Costs::new(&rows);
        let limit = CACHE_ROWS * CACHE_ROWS;
        assert_eq!(prices.edges.len(), limit);
        for at in [0, limit - 1, limit, n * n - 1] {
            let (a, b) = (at / n, at % n);
            let expected = rows[a].penalty(&rows[b]);
            assert_eq!(prices.edge(a, b), expected);
            if let Some(slot) = prices.edges.get(at) {
                assert_eq!(slot.get(), expected);
            }
        }
        // An out-of-range slot cannot alias the first cached pair.
        assert_eq!(prices.edge(0, 0), rows[0].penalty(&rows[0]));
    }

    #[test]
    fn greedy_does_not_exclude_a_better_choice_or_cache_a_rejection() {
        let rows = synthetic_profiles(89);
        let prices = Costs::new(&rows[..32]);
        for (a, old) in rows[..32].iter().enumerate() {
            for (b, new) in rows[..32].iter().enumerate() {
                let score = old.penalty(new);
                let minimal_win = score.next_up();
                let bounded = prices.compare(a, b, 0.);
                assert!(bounded.is_infinite());
                assert_eq!(prices.compare(a, b, minimal_win), score);
                assert_eq!(prices.edge(a, b), score);
            }
        }
    }

    #[test]
    fn a_sparse_tail_uses_the_measured_width_and_restores_slots_on_cancel() {
        let n = CACHE_ROWS + 1;
        let mut rows = vec![Profile::default(); 5_000];
        let slots: Vec<_> = (0..n).map(|i| rows.len() - 1 - 2 * i).collect();
        for (i, &id) in slots.iter().enumerate() {
            rows[id] = song((i % 43) as u16, (i % 17) as u16);
        }
        let costs = Costs::indexed(&rows, &slots);
        assert_eq!(costs.width, n);
        assert_eq!(costs.edges.len(), CACHE_ROWS * CACHE_ROWS);
        let join = rows[slots[2]].penalty(&rows[slots[1]]);
        assert_eq!(costs.edge(2, 1), join);
        assert_eq!(costs.edges[2 * n + 1].get(), join);
        assert_eq!(
            costs.edge(n - 1, 0),
            rows[slots[n - 1]].penalty(&rows[slots[0]])
        );
        let mut order = slots.clone();
        super::optimize(&mut order, &rows, true, &|| true);
        assert_eq!(order, slots);
    }

    #[test]
    fn sparse_mix_matches_the_same_search_on_original_occurrences() {
        let source = synthetic_profiles(73);
        let mut rows = vec![Profile::default(); 500];
        let mut slots: Vec<_> = (3..500).step_by(17).rev().collect();
        for (i, &id) in slots.iter().enumerate() {
            rows[id] = source[i % 23];
        }
        let mut expected = slots.clone();
        let prices = Costs::new(&rows);
        if fit_route(&mut expected, &prices) == 2 {
            revisit_opening(&mut expected, &prices, false);
        }
        optimize(&mut slots, &rows, false);
        assert_eq!(slots, expected);
    }

    #[test]
    fn a_long_mix_improves_on_greedy_and_keeps_every_recording() {
        let profiles = synthetic_profiles(12_345_678);
        let mut order: Vec<_> = (0..profiles.len()).collect();
        let mut baseline = order.clone();
        greedy(&mut baseline, &Costs::new(&profiles));
        optimize(&mut order, &profiles, true);
        let before = total(&baseline, &profiles);
        let after = total(&order, &profiles);
        eprintln!("424 synthetic tracks, greedy cost {before:.2}, refined cost {after:.2}");
        assert!(after < before);
        assert_eq!(order[0], 0);
        order.sort_unstable();
        assert!(order.into_iter().eq(0..profiles.len()));
    }

    #[test]
    #[ignore = "Compare greedy and refined routes from local numeric edge measurements"]
    fn compare_local_album_edges() {
        let Some(path) = std::env::var_os("LUMA_MIX_EDGES") else {
            return;
        };
        let profiles: Vec<Profile> = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        assert!(profiles.len() >= 30 && profiles.iter().all(|p| p.valid_values()));
        let report = |order: &[usize]| {
            let (mut jumps, mut bad_pulse, mut known, mut bass) = (0, 0, 0, 0);
            for w in order.windows(2) {
                let (a, b) = (profiles[w[0]].tail.unwrap(), profiles[w[1]].head.unwrap());
                jumps += usize::from(a.level.abs_diff(b.level) >= 6);
                bass += u32::from(a.bass.abs_diff(b.bass));
                if let Some((x, y)) = a.bpm.zip(b.bpm) {
                    known += 1;
                    bad_pulse += usize::from(x.max(y) * 100 > x.min(y) * 108);
                }
            }
            (total(order, &profiles), jumps, bad_pulse, known, bass)
        };
        for offset in [0, 7, 17] {
            let mut original: Vec<_> = (0..profiles.len()).collect();
            original.rotate_left(offset);
            let mut simple = original.clone();
            let mut refined = original.clone();
            greedy(&mut simple, &Costs::new(&profiles));
            optimize(&mut refined, &profiles, true);
            eprintln!(
                "offset={offset} order={:?} greedy={:?} refined={:?}",
                report(&original),
                report(&simple),
                report(&refined)
            );
            refined.sort_unstable();
            assert!(refined.into_iter().eq(0..profiles.len()));
        }
    }

    // A reference route has access to the same local tempo and key evidence
    // but no levels, phrase windows, artist hints or future connections.
    fn bpm_key_route(profiles: &[Profile]) -> Vec<usize> {
        let stripped: Vec<_> = profiles
            .iter()
            .map(|p| {
                let edge = |e: Option<EdgeProfile>| EdgeProfile {
                    bpm: e.and_then(|v| v.bpm).or(p.bpm),
                    key: e.and_then(|v| v.key).or(p.key),
                    bass: 0,
                    level: 0,
                    shape: None,
                    spectrum: None,
                };
                Profile {
                    bpm: p.bpm,
                    key: p.key,
                    intro: Some(0),
                    outro: Some(0),
                    head: Some(edge(p.head)),
                    tail: Some(edge(p.tail)),
                    ..Profile::default()
                }
            })
            .collect();
        let mut order: Vec<_> = (0..profiles.len()).collect();
        greedy(&mut order, &Costs::new(&stripped));
        order
    }

    #[test]
    #[ignore = "Compare complete sequences using anonymous, precomputed local profiles"]
    fn compare_album_sequences() {
        let Some(path) = std::env::var_os("LUMA_MIX_SEQUENCE") else {
            return;
        };
        let input: Vec<(Profile, Option<u32>)> =
            serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        assert_eq!(input.len(), 60);
        assert!(input.iter().all(|(p, _)| p.valid_values() && p.useful()));
        if std::env::var_os("LUMA_MIX_MATRIX").is_some() {
            for (p, _) in &input {
                let costs: Vec<_> = input.iter().map(|(q, _)| p.penalty(q)).collect();
                eprintln!("PAIR_COSTS={}", serde_json::to_string(&costs).unwrap());
            }
        }
        for n in [10, 30, input.len()] {
            for (index, chunk) in input.chunks_exact(n).enumerate() {
                let (profiles, rows): (Vec<_>, Vec<_>) = chunk
                    .iter()
                    .enumerate()
                    .map(|(i, (p, credit))| {
                        let artist = credit.map(|n| format!("Artist {n}"));
                        let row = serde_json::json!({
                            "artist":artist, "row_id":i.to_string(), "url":format!("https://example.invalid/{i}")
                        });
                        (*p, row)
                    })
                    .unzip();
                let simple = bpm_key_route(&profiles);
                let mut previous: Vec<_> = (0..n).collect();
                fit_route(&mut previous, &Costs::new(&profiles));
                super::super::separate_artists(&mut previous, &rows, &profiles);
                let (_, mixed) = super::super::arrange(&rows, &profiles).unwrap();
                for route in [&simple, &previous, &mixed] {
                    let mut slots = route.to_vec();
                    slots.sort_unstable();
                    assert!(slots.into_iter().eq(0..n));
                    assert_eq!(route[0], 0);
                }
                eprintln!(
                    "SEQUENCE={}",
                    serde_json::json!({
                        "size":n, "start":index*n, "base":simple, "before":previous, "mix":mixed
                    })
                );
            }
        }
    }

    #[test]
    fn bit_members_are_exact_even_at_the_highest_bit() {
        let high = usize::BITS as usize - 1;
        assert!(members(0).next().is_none());
        assert_eq!(
            members((1 << high) | 5).collect::<Vec<_>>(),
            vec![0, 2, high]
        );
    }

    #[test]
    fn old_profiles_have_fewer_large_jumps_across_long_mixes() {
        // Measure the joins themselves, independent of the scoring weights.
        let (mut tempo, mut keys, mut levels) = (0, 0, 0);
        for seed in 12_345_678..12_345_690 {
            let profiles = synthetic_profiles(seed);
            let mut order: Vec<_> = (0..profiles.len()).collect();
            optimize(&mut order, &profiles, true);
            for pair in order.windows(2) {
                let a = profiles[pair[0]].tail.unwrap();
                let b = profiles[pair[1]].head.unwrap();
                let left = f64::from(a.bpm.unwrap());
                let right = f64::from(b.bpm.unwrap());
                let (lo, hi) = (left.min(right), left.max(right));
                let drift = (hi - lo).min((hi * 0.5 - lo).abs()) / lo;
                tempo += i32::from(drift > 0.08);
                let (x, m) = a.key.unwrap();
                let (y, n) = b.key.unwrap();
                let d = x.abs_diff(y);
                keys += i32::from(d.min(12 - d) + u8::from(m != n) > 1);
                levels += i32::from(a.level.abs_diff(b.level) >= 6);
            }
        }
        eprintln!("5,076 joins: {tempo} beyond 8%, {keys} far keys, {levels} at least 6 dB");
        // Version 1 of the playlist ordering on these same profiles.
        assert!(tempo < 42 && keys < 211 && levels < 290);
    }
}
