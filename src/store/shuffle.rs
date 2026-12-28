//! An explicit playlist permutation. Keep complete rows, including repeats,
//! independent of Jam, Smart Mix and the catalogue.
use crate::music::{string, variety::artist};
use rand::{Rng, seq::SliceRandom};
use serde_json::Value;
use std::collections::HashMap;

pub(super) fn apply(tracks: &mut Vec<Value>, previous: Option<&Value>, rng: &mut impl Rng) {
    if tracks.len() < 2 {
        return;
    }
    let mut order: Vec<_> = (0..tracks.len()).collect();
    order.shuffle(rng);
    spread(&mut order, tracks, true, rng);

    // Only the active playlist follows the current queue. A rotation keeps
    // the circular order intact and avoids starting with the same recording.
    if let Some(last) = previous {
        let name = artist(last);
        let url = string(last, "url");
        let different = |&i: &usize| url.is_empty() || string(&tracks[i], "url") != url;
        let first = order
            .iter()
            .position(|&i| different(&i) && (name.is_empty() || artist(&tracks[i]) != name))
            .or_else(|| order.iter().position(different));
        if let Some(i) = first {
            order.rotate_left(i);
        }
    }
    *tracks = order
        .into_iter()
        .map(|i| std::mem::take(&mut tracks[i]))
        .collect();
}

fn spread(rows: &mut [usize], tracks: &[Value], by_artist: bool, rng: &mut impl Rng) {
    // Use the shuffled input order for ties. Never let a hash map's
    // iteration order decide which track the user hears.
    let mut names = HashMap::new();
    let mut slots = HashMap::new();
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for &i in rows.iter() {
        let track = &tracks[i];
        let name = if by_artist {
            // A large playlist often repeats the exact same display label.
            names
                .entry(string(track, "artist"))
                .or_insert_with(|| artist(track))
                .clone()
        } else {
            String::new()
        };
        // Unknown credits are independent. Only copies of the very same
        // recording have a reason to share a slot without artist metadata.
        let url = if name.is_empty() {
            string(track, "url")
        } else {
            ""
        };
        let group = if name.is_empty() && url.is_empty() {
            groups.len()
        } else {
            *slots.entry((name, url)).or_insert(groups.len())
        };
        if group == groups.len() {
            groups.push(Vec::new());
        }
        groups[group].push(i);
    }
    if groups.len() == rows.len() {
        return;
    }
    let largest = (0..groups.len()).max_by_key(|&i| groups[i].len()).unwrap();
    let mut lead = groups.swap_remove(largest);
    let mut rest: Vec<_> = groups.into_iter().flatten().collect();
    let mut out = rows.iter_mut();
    if lead.len() > rest.len() {
        // Space recordings within the dominant artist as well, including
        // playlists with just that artist.
        if by_artist {
            spread(&mut lead, tracks, false, rng);
        }
        if rest.is_empty() {
            rows.copy_from_slice(&lead);
            return;
        }
        rest.shuffle(rng);
        if by_artist {
            // Keep the rarer artists varied in their own sequence. Each
            // such subproblem has fewer than half the remaining rows.
            spread(&mut rest, tracks, true, rng);
        }
        // Distribute runs on a circle so looping the playlist cannot join
        // two full runs. Cut inside a run to remove one adjacent repeat.
        let gaps = rest.len();
        let mut lengths = vec![lead.len() / gaps; gaps];
        for n in &mut lengths[..lead.len() % gaps] {
            *n += 1;
        }
        lengths.shuffle(rng);
        let mut cut = 0;
        let mut songs = lead.into_iter();
        let total = out.len();
        for (n, other) in lengths.into_iter().zip(rest) {
            if cut == 0 && n > 1 {
                cut = total - out.len() + rng.random_range(1..n);
            }
            for song in songs.by_ref().take(n).chain([other]) {
                *out.next().unwrap() = song;
            }
        }
        rows.rotate_left(cut);
        return;
    }

    // Deal every other artist around the largest group. No group can be
    // larger than the number of gaps, so a gap never gets that artist twice.
    let mut gaps: Vec<_> = (0..lead.len()).collect();
    gaps.shuffle(rng);
    let count = lead.len();
    let mut chunk = Vec::new();
    for (song, gap) in lead.into_iter().zip(gaps) {
        chunk.clear();
        chunk.extend(rest.iter().skip(gap).step_by(count).copied());
        chunk.shuffle(rng);
        *out.next().unwrap() = song;
        for &i in &chunk {
            *out.next().unwrap() = i;
        }
    }
    rows.rotate_left(rng.random_range(0..rows.len()));
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::{SeedableRng, rngs::StdRng};
    use serde_json::json;
    use std::collections::HashSet;

    fn song(row: usize, name: &str, recording: usize) -> Value {
        json!({"row_id":row,"artist":name,"title":format!("Song {recording}"),
            "url":format!("https://example.test/{recording}"),"duration":120+recording,"color":[row,0,1]})
    }

    fn shuffled(input: &[Value], last: Option<&Value>, seed: u64) -> Vec<Value> {
        let mut tracks = input.to_vec();
        apply(&mut tracks, last, &mut StdRng::seed_from_u64(seed));
        let mut sorted = tracks.clone();
        sorted.sort_by_key(|t| t["row_id"].as_u64().unwrap());
        assert_eq!(sorted, input);
        tracks
    }

    #[test]
    fn small_and_unlabelled_lists_keep_the_original_random_draw() {
        for n in [0, 1, 2, 12] {
            let input: Vec<_> = (0..n)
                .map(|i| song(i, if i % 2 == 0 { "" } else { "Unknown Artist" }, i))
                .collect();
            let mut expected = input.clone();
            expected.shuffle(&mut StdRng::seed_from_u64(42));
            assert_eq!(shuffled(&input, None, 42), expected);
        }
    }

    #[test]
    fn spacing_reaches_the_minimum_adjacent_repeats_and_keeps_every_row() {
        let mut draws = HashSet::new();
        for n in 1..=12 {
            let names = ["A", "A - Topic", "AVEVO", "A feat. B"];
            let mut tracks: Vec<_> = (0..n).map(|i| song(i, names[i % 4], i % 4)).collect();
            for name in ["B", "B", "C", "C", "D", "E"] {
                tracks.push(song(tracks.len(), name, tracks.len()));
            }
            for seed in 0..8 {
                let out = shuffled(&tracks, None, seed);
                let adjacent = out
                    .windows(2)
                    .filter(|pair| artist(&pair[0]) == artist(&pair[1]))
                    .count();
                assert_eq!(adjacent, n.saturating_sub(7));
                assert!(out.windows(2).all(|pair| pair[0]["url"] != pair[1]["url"]));
                if n == 6 {
                    draws.insert(
                        out.iter()
                            .map(|t| t["row_id"].as_u64().unwrap())
                            .collect::<Vec<_>>(),
                    );
                }
            }
        }
        assert_eq!(draws.len(), 8);
    }

    #[test]
    fn looping_a_dominant_artist_list_never_joins_two_full_runs() {
        let mut rows: Vec<_> = (0..28).map(|i| song(i, "A", i)).collect();
        for name in ["B", "B", "B", "C", "C", "C", "D", "D"] {
            rows.push(song(rows.len(), name, rows.len()));
        }
        for seed in 0..16 {
            for prior in [None, Some(&rows[0])] {
                let out = shuffled(&rows, prior, seed);
                let mut run = 0;
                let mut last_other = None;
                for track in out.iter().cycle().take(2 * out.len()) {
                    if track["artist"] == "A" {
                        run += 1;
                        assert!(run <= 4);
                    } else {
                        if last_other.is_some() {
                            assert!((3..=4).contains(&run));
                            assert_ne!(last_other, Some(&track["artist"]));
                        }
                        last_other = Some(&track["artist"]);
                        run = 0;
                    }
                }
            }
        }
    }

    #[test]
    fn an_active_list_can_follow_the_queue_without_repeating_the_last_recording() {
        for name in ["One", "Unknown Artist"] {
            let rows: Vec<_> = (0..8).map(|i| song(i, name, i % 2)).collect();
            for seed in 0..12 {
                let out = shuffled(&rows, Some(&rows[0]), seed);
                assert_ne!(out[0]["url"], rows[0]["url"]);
                assert!(out.windows(2).all(|pair| pair[0]["url"] != pair[1]["url"]));
            }
        }
        let rows: Vec<_> = (0..6)
            .map(|i| song(i, if i % 2 == 0 { "A" } else { "B" }, i))
            .collect();
        let last = song(9, "A - Topic", 9);
        let out = shuffled(&rows, Some(&last), 78);
        assert_eq!(out[0]["artist"], "B");
        let identical: Vec<_> = (0..6).map(|i| song(i, "One", 1)).collect();
        assert_eq!(shuffled(&identical, Some(&identical[0]), 55).len(), 6);
    }
}
