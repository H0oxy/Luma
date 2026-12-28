//! A bounded tie-break for fresh Jam recommendations. The queue remains
//! the sole owner of playback order, cancellation and pair preparation.
use super::{Profile, Profiles, id};
use crate::{
    music::{string, variety::Ranked},
    store::url_key,
};
use serde_json::Value;
use std::time::Instant;

#[cfg(test)]
mod tests;

// Keep the remainder of a normal 20-song batch in the original order.
// The refill worker uses that tail for artist memory and seed rotation.
const HORIZON: usize = 10;

fn prefer_second(a: Profile, x: Profile, y: Profile, following: Option<Profile>) -> bool {
    let (Some((base, _)), Some((alternative, true))) = (a.jam_cost(x), a.jam_cost(y)) else {
        return false;
    };
    // Require a direct local pulse match and a clear margin on the existing
    // Smart Mix cost scale. Marginal differences keep the catalogue order.
    let gain = base - alternative;
    if gain < 1.0_f32.max(base * 0.25) {
        return false;
    }

    // Don't trade a better first join for a worse run of measured joins.
    // Compare each neighboring edge only when both orders have evidence.
    let delta = |old: Option<(f32, bool)>, new: Option<(f32, bool)>| {
        old.zip(new).map_or(0., |(old, new)| old.0 - new.0)
    };
    let middle = delta(x.jam_cost(y), y.jam_cost(x));
    let end = following.map_or(0., |z| delta(y.jam_cost(z), x.jam_cost(z)));
    gain + middle + end >= 1.
}

impl Profiles {
    pub(in crate::engine) fn refine_jam(
        &self,
        previous: Option<&Value>,
        mut ranked: Ranked,
        tracks: &mut [Value],
        deadline: Instant,
    ) {
        let Some(state) = self.data.try_lock() else {
            return;
        };
        if state.rows.is_empty() || tracks.len() < 2 || Instant::now() >= deadline {
            return;
        }
        let profile = |row: &Value| {
            let duration = row["duration"].as_f64()?;
            let key = url_key(string(row, "url"));
            let (seconds, measurement) = *state.rows.get(&id(&key))?;
            (duration > 0. && seconds > 0 && (duration - f64::from(seconds)).abs() <= 1.)
                .then_some(measurement)
        };
        let mut last = previous.and_then(profile);
        let mut rows = Vec::with_capacity(HORIZON + 1);
        for row in tracks.iter().take(HORIZON + 1) {
            if Instant::now() >= deadline {
                return;
            }
            rows.push(profile(row));
        }
        drop(state);

        // Only disjoint adjacent swaps in the first ten. Do not publish a
        // partial order when the budget expires, or revisit a cached picker.
        let mut swaps = Vec::new();
        let mut i = 0;
        while i + 1 < rows.len().min(HORIZON) {
            if Instant::now() >= deadline {
                return;
            }
            let first = rows[i];
            if let (Some(a), Some(x), Some(y)) = (last, first, rows[i + 1])
                && prefer_second(a, x, y, rows.get(i + 2).copied().flatten())
                && ranked.try_swap(i, previous)
            {
                swaps.push(i);
                i += 1;
            }
            // After a swap the original first row follows its challenger.
            last = first;
            i += 1;
        }
        if Instant::now() < deadline {
            for i in swaps {
                tracks.swap(i, i + 1);
            }
        }
    }
}
