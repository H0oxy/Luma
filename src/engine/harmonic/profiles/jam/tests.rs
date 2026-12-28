use super::*;
use crate::engine::harmonic::{analysis::measure, tests::synthetic};
use crate::music::variety::Recent;
use serde_json::json;
use std::{sync::OnceLock, time::Duration};

fn song(i: usize, name: &str) -> Value {
    json!({"artist":name, "title":format!("Song {i}"), "duration":180,
        "url":format!("https://www.youtube.com/watch?v={i:011}")})
}

fn fixture() -> [Profile; 2] {
    static DATA: OnceLock<[Profile; 2]> = OnceLock::new();
    *DATA.get_or_init(|| {
        [120, 150].map(|bpm| {
            let pcm = synthetic([261.63, 329.63, 392.], bpm, 0, 0);
            measure(&pcm, Some(&pcm), false)
        })
    })
}

fn save(db: &Profiles, track: &Value, p: Profile) {
    db.insert(&url_key(string(track, "url")), 180., p);
}

fn choose(db: &Profiles, a: &Value, input: &[Value]) -> Vec<Value> {
    let mut tracks = input.to_vec();
    let ranked = Recent::from_newest([a].into_iter()).order(&mut tracks, input.len());
    db.refine_jam(
        Some(a),
        ranked,
        &mut tracks,
        Instant::now() + Duration::from_secs(1),
    );
    tracks
}

#[test]
fn measured_edges_can_break_a_tie_without_overriding_the_artist_order() {
    let dir = tempfile::tempdir().unwrap();
    let db = Profiles::load(dir.path());
    let [slow, fast] = fixture();
    assert!(slow.jam_cost(slow).is_some(), "{slow:?}");
    assert!(slow.jam_cost(fast).is_some(), "{fast:?}");
    let a = song(0, "A");
    let first = song(1, "X");
    let second = song(2, "B");
    let rows = [first.clone(), second.clone()];
    save(&db, &a, slow);
    save(&db, &first, fast);
    save(&db, &second, slow);
    assert_eq!(choose(&db, &a, &rows), [second.clone(), first.clone()]);
    let mut alias = second;
    alias["artist"] = json!("A - Topic");
    let repeat = [first, alias];
    assert_eq!(choose(&db, &a, &repeat), repeat);
    let mut collision = rows.to_vec();
    collision.push(song(3, "X"));
    assert_eq!(choose(&db, &a, &collision), collision);
    save(&db, &rows[0], slow);
    assert_eq!(choose(&db, &a, &rows), rows);
}

#[test]
fn only_the_facing_pulses_count_and_the_next_join_can_veto_an_exchange() {
    let [slow, fast] = fixture();
    assert!(prefer_second(slow, fast, slow, None));
    // This would only move the two tempo jumps down the queue.
    assert!(!prefer_second(slow, fast, slow, Some(slow)));
    let mut body_only = slow;
    body_only.head = None;
    assert!(!prefer_second(slow, fast, body_only, None));
    let mut octave = serde_json::to_value(slow).unwrap();
    octave["head"]["bpm"] = json!(60);
    let octave = serde_json::from_value(octave).unwrap();
    assert!(!slow.jam_cost(octave).unwrap().1);
    assert!(!prefer_second(slow, fast, octave, None));
    let mut same_edge = slow;
    same_edge.bpm = fast.bpm;
    assert!(prefer_second(slow, fast, same_edge, None));
}

#[test]
fn partial_mismatched_busy_and_expired_profiles_leave_the_original_choice_intact() {
    let dir = tempfile::tempdir().unwrap();
    let db = Profiles::load(dir.path());
    let [slow, fast] = fixture();
    let a = song(0, "A");
    let input = [song(1, "X"), song(2, "B")];
    assert_eq!(choose(&db, &a, &input), input);
    save(&db, &a, slow);
    save(&db, &input[1], slow);
    assert_eq!(choose(&db, &a, &input), input);
    let mut legacy = fast;
    legacy.measurement_version = 0;
    save(&db, &input[0], legacy);
    assert_eq!(choose(&db, &a, &input), input);
    let mut weak = serde_json::to_value(fast).unwrap();
    weak["head"]["shape"]["steady"] = json!(false);
    save(&db, &input[0], serde_json::from_value(weak).unwrap());
    assert_eq!(choose(&db, &a, &input), input);
    save(&db, &input[0], fast);
    for duration in [json!(null), json!(0), json!(183)] {
        let mut stale = input.clone();
        stale[0]["duration"] = duration;
        assert_eq!(choose(&db, &a, &stale), stale);
    }
    let mut expired = input.clone();
    let ranked = Recent::from_newest([&a].into_iter()).order(&mut expired, input.len());
    db.refine_jam(Some(&a), ranked, &mut expired, Instant::now());
    assert_eq!(expired, input);
    let guard = db.data.lock();
    assert_eq!(choose(&db, &a, &input), input);
    drop(guard);
    assert_ne!(choose(&db, &a, &input), input);
}

#[test]
fn actual_successor_follows_the_queue_tail_and_disabled_smart_keeps_catalogue_order() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _) = crate::App::new(dir.path());
    let mut e = app.inner.lock();
    let [slow, fast] = fixture();
    let a = song(0, "A");
    let rows = [song(1, "X"), song(2, "B")];
    let pid = e.lib.active.clone();
    e.lib.add(&pid, vec![a.clone()]);
    e.take_next();
    e.paused = false;
    save(&e.profiles, &a, slow);
    save(&e.profiles, &rows[0], fast);
    save(&e.profiles, &rows[1], slow);
    for (seconds, gapless, swap) in [(0, true, false), (5, false, false), (5, true, true)] {
        e.s["crossfade_seconds"] = json!(seconds);
        e.s["crossfade_gapless"] = json!(gapless);
        let mut sorted = rows.clone();
        e.order_jam(&mut sorted, Some("a"));
        assert_eq!(sorted[0], rows[usize::from(swap)]);
    }
    // A replacement upload can have a different ending from the original.
    e.current.as_mut().unwrap().alternative = Some("https://soundcloud.com/test/other".into());
    let mut alternate = rows.clone();
    e.order_jam(&mut alternate, Some("a"));
    assert_eq!(alternate, rows);
    e.current.as_mut().unwrap().alternative = None;
    let manual = song(3, "Manual");
    save(&e.profiles, &manual, fast);
    e.enqueue_manual(manual.clone());
    let mut sorted = rows.clone();
    e.order_jam(&mut sorted, None);
    assert_eq!(sorted, rows);
    assert_eq!(e.orders.len(), 1);
    assert_eq!(e.orders[0].meta, manual);
    assert_eq!(e.lib.get(&pid).unwrap().tracks.as_slice(), [a]);
    assert!(e.upcoming.is_empty());
}

#[test]
fn a_first_page_keeps_each_ten_and_moves_every_song_by_at_most_one_slot() {
    let dir = tempfile::tempdir().unwrap();
    let db = Profiles::load(dir.path());
    let [slow, fast] = fixture();
    let a = song(0, "A");
    save(&db, &a, slow);
    let rows: Vec<_> = (1..=20).map(|i| song(i, &format!("Artist {i}"))).collect();
    for (i, t) in rows.iter().enumerate() {
        save(&db, t, if i == 9 || i == 11 { fast } else { slow });
    }
    assert!(prefer_second(slow, fast, slow, Some(fast)));
    let sorted = choose(&db, &a, &rows);
    assert_eq!(rows, sorted);
    for (i, t) in rows.iter().enumerate() {
        save(&db, t, if i % 2 == 0 { fast } else { slow });
    }
    let ranked = choose(&db, &a, &rows);
    assert_ne!(ranked[..10], rows[..10]);
    assert_eq!(ranked[10..], rows[10..]);
    for (i, t) in ranked.iter().enumerate() {
        let j = rows.iter().position(|row| row == t).unwrap();
        assert_eq!(i / 10, j / 10);
        assert!(i.abs_diff(j) <= 1);
    }
}
