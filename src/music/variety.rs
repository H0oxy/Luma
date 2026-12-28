//! Local ordering only. An extractor gives us a ranked list, not similarity
//! scores. Keep a short horizon and leave ties in the provider's order.
use super::{fallback::clean, string};
use serde_json::Value;
use std::collections::VecDeque;

const WEIGHTS: [usize; 8] = [8, 4, 3, 2, 2, 1, 1, 1];
pub(crate) const WINDOW: usize = 12;

pub(crate) fn artist(track: &Value) -> String {
    let name = string(track, "artist").trim();
    let mut name = clean(name.strip_suffix("VEVO").unwrap_or(name));
    if let Some(at) = [" feat ", " ft ", " featuring "]
        .iter()
        .filter_map(|s| name.find(s))
        .min()
    {
        name.truncate(at);
    }
    match name.as_str() {
        "unknown"
        | "unknown artist"
        | "various artists"
        | "n a"
        | "неизвестный исполнитель"
        | "неизвестный артист"
        | "неизвестен"
        | "разные исполнители" => String::new(),
        _ => name,
    }
}

#[derive(Default)]
struct Credit {
    artist: String,
    title: String,
    seconds: f64,
}

impl Credit {
    fn new(track: &Value) -> Self {
        Self {
            artist: artist(track),
            title: clean(string(track, "title")),
            seconds: track["duration"].as_f64().unwrap_or_default(),
        }
    }

    // Only a soft preference. Different uploads of a recording can share
    // credits and length, and different editions must remain selectable.
    fn similar_upload(&self, other: &Self) -> bool {
        !self.title.is_empty()
            && self.title == other.title
            && self.seconds > 0.
            && other.seconds > 0.
            && (self.seconds - other.seconds).abs() <= 2.
    }

    fn penalty(&self, history: &[Credit]) -> usize {
        if self.artist.is_empty() {
            return 0;
        }
        let mut cost = 0;
        for (prior, weight) in history.iter().rev().zip(WEIGHTS) {
            if prior.artist == self.artist {
                cost += weight;
                if prior.similar_upload(self) {
                    cost += WINDOW;
                }
            }
        }
        cost
    }
}

pub(crate) struct Recent(VecDeque<Credit>);

impl Recent {
    pub(crate) fn from_newest<'a>(rows: impl Iterator<Item = &'a Value>) -> Self {
        Self(rows.take(WEIGHTS.len()).map(Credit::new).collect())
    }

    fn push(&mut self, credit: Credit) {
        self.0.push_front(credit);
        self.0.truncate(WEIGHTS.len());
    }

    pub(crate) fn seed(&mut self, artist: &str) {
        if !artist.is_empty() && self.0.front().is_none_or(|last| last.artist != artist) {
            self.push(Credit {
                artist: artist.into(),
                ..Credit::default()
            });
        }
    }

    pub(crate) fn order(self, tracks: &mut [Value], limit: usize) -> Ranked {
        let n = limit.min(tracks.len());
        let offset = self.0.len();
        let mut rows: Vec<_> = self
            .0
            .into_iter()
            .rev()
            .chain(tracks.iter().take(n + WINDOW - 1).map(Credit::new))
            .collect();
        for start in offset..offset + n {
            let end = (start + WINDOW).min(rows.len());
            let next = (start..end)
                .min_by_key(|&i| i - start + rows[i].penalty(&rows[..start]))
                .unwrap();
            tracks[start - offset..=next - offset].rotate_right(1);
            rows[start..=next].rotate_right(1);
        }
        rows.truncate(offset + n);
        Ranked { rows, offset }
    }
}

// Keep the same normalized credits for a possible transition tie-break.
// One adjacent exchange only affects these two songs and the next eight.
pub(crate) struct Ranked {
    rows: Vec<Credit>,
    offset: usize,
}

impl Ranked {
    pub(crate) fn try_swap(&mut self, index: usize, previous: Option<&Value>) -> bool {
        let i = self.offset + index;
        let (x, y) = (&self.rows[i].artist, &self.rows[i + 1].artist);
        if x != y
            && (!y.is_empty()
                && (self.rows[..i].last().is_some_and(|s| s.artist == *y)
                    || index == 0 && previous.is_some_and(|s| artist(s) == *y))
                || !x.is_empty() && self.rows.get(i + 2).is_some_and(|s| s.artist == *x))
        {
            return false;
        }
        let cost = |rows: &[Credit]| {
            (i..rows.len().min(i + 2 + WEIGHTS.len()))
                .map(|j| rows[j].penalty(&rows[..j]))
                .sum::<usize>()
        };
        let before = cost(&self.rows);
        self.rows.swap(i, i + 1);
        if cost(&self.rows) > before {
            self.rows.swap(i, i + 1);
            return false;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn row(n: usize, name: &str) -> Value {
        json!({"artist":name,"title":format!("Song {n}"),"duration":180,"url":format!("https://example.test/{n}")})
    }

    #[test]
    fn a_tie_break_cannot_pull_a_repeat_closer_or_move_one_into_the_next_window() {
        let a = row(0, "A");
        let b = row(1, "B");
        let mut rows = vec![row(2, "X"), row(3, "B")];
        let mut ranked = Recent::from_newest([&a, &b].into_iter()).order(&mut rows, 2);
        assert_eq!(rows[0]["artist"], "X");
        // Moving B forward would bring the last B from three to two places away.
        assert!(!ranked.try_swap(0, Some(&a)));
        let mut rows = vec![row(2, "X"), row(3, "Y"), row(4, "Z"), row(5, "X")];
        let mut ranked = Recent::from_newest([&a].into_iter()).order(&mut rows, 4);
        assert!(!ranked.try_swap(0, Some(&a)));
        // The rejected proposal must not have modified the retained history.
        assert!(ranked.try_swap(1, Some(&a)));
    }

    #[test]
    fn close_alternative_can_lead_but_the_tail_cannot_jump_to_the_front() {
        let mut tracks: Vec<_> = (0..60)
            .map(|i| {
                row(
                    i,
                    match i {
                        1 => "B",
                        2 => "C",
                        31 => "D",
                        _ => "A",
                    },
                )
            })
            .collect();
        let mut recent = Recent::from_newest(std::iter::empty());
        recent.seed("a");
        recent.order(&mut tracks, 10);
        assert_eq!(tracks[0]["artist"], "B");
        assert_eq!(tracks[1]["artist"], "C");
        assert_eq!(tracks[31]["artist"], "D");
        assert_eq!(tracks.iter().filter(|v| v["artist"] == "A").count(), 57);
    }

    #[test]
    fn artist_aliases_are_local_and_unknown_credits_do_not_form_a_band() {
        for name in [
            "Alpha - Topic",
            "ALPHAVEVO",
            "Alpha feat. Other",
            " alpha (Official Video) ",
        ] {
            assert_eq!(artist(&row(0, name)), "alpha");
        }
        for name in [
            "",
            "???",
            "N/A",
            "Unknown Artist",
            "Various Artists - Topic",
            "Неизвестный исполнитель",
        ] {
            assert!(artist(&row(0, name)).is_empty());
        }
        let mut source = vec![row(0, ""), row(1, "Unknown"), row(2, "A")];
        let before = source.clone();
        Recent::from_newest(std::iter::empty()).order(&mut source, 50);
        assert_eq!(before, source);
    }

    #[test]
    fn reuploads_drop_behind_another_song_without_banning_a_solo_artist() {
        let played = row(0, "A - Topic");
        let upload = json!({"artist":"A","title":"Song 0 (Official Audio)","duration":181,"url":"https://example.test/other"});
        let mut tracks = vec![upload.clone(), row(1, "A"), row(2, "A")];
        Recent::from_newest([&played].into_iter()).order(&mut tracks, 50);
        assert_eq!(tracks, [row(1, "A"), row(2, "A"), upload]);
        let mut tracks = vec![row(0, "A"), row(1, "A"), row(2, "A")];
        let before = tracks.clone();
        let old = row(9, "X");
        Recent::from_newest(std::iter::repeat_n(&old, 8).chain([&played])).order(&mut tracks, 50);
        assert_eq!(tracks, before);
    }
}
