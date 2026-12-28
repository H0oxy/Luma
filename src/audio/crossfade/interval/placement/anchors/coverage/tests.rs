use super::super::super::{Plan, RATE};
use super::*;

fn event(tick: usize) -> Event {
    Event {
        tick,
        kind: "test",
        pulses: 0,
        period: None,
    }
}

#[test]
fn only_an_active_sustained_decline_can_supply_a_new_exit() {
    let mut old = vec![1e-8; 500];
    let mut low = vec![1e-8; 500];
    old[198..200].fill(0.2);
    assert!(!decline(&old, &low, 200));
    old[..200].fill(0.02);
    assert!(decline(&old, &low, 200));
    assert!(!decline(&old, &low, 95));
    assert!(!decline(&old, &low, 490));
    low[211..217].fill(0.008);
    assert!(!decline(&old, &low, 200));
    low.fill(1e-8);
    low[190..207].fill(0.008);
    assert!(decline(&old, &low, 200));
    low.fill(1e-8);
    low[405..413].fill(0.008);
    assert!(!decline(&old, &low, 200));
    low.fill(1e-8);
    old[420..435].fill(0.02);
    assert!(!decline(&old, &low, 200));
    old.fill(0.02);
    assert!(!decline(&old, &low, 200));
}

#[test]
fn keep_the_full_recording_for_both_exit_and_entrance_alternatives() {
    let plan = Plan::plain(4 * RATE).unwrap();
    let mut old = vec![0.01; 4600];
    old[4120..].fill(1e-8);
    let mut new = vec![1e-8; 3200];
    new[20..].fill(0.0007);
    let low = vec![1e-8; 4600];
    let ctx = Context {
        base: &plan,
        len: 4600 * HOP,
        finish: 4600 * HOP,
        last: 4300,
        first: 20,
        old: &old,
        new: &new,
        low_a: &low,
        low_b: &low,
    };
    let project = |x, t| ctx.place(event(x), event(t)).unwrap();
    let original = [project(4350, 20), project(4350, 125), project(4350, 200)];
    let rows = [
        original[0],
        project(4360, 125),
        project(4140, 125),
        project(4350, 225),
        project(4350, 310),
    ];
    let second = additional(&rows, &original, 20, true);
    assert_eq!(second.len(), 1);
    assert_eq!(second[0].exit.tick, 4140);
    assert_eq!(second[0].edge.join, (4140 - 125) * HOP);
    let later = additional(&rows, &original, 20, false);
    assert_eq!(later.len(), 2);
    assert_eq!(later[1].entry.tick, 310);
    assert!(additional(&rows, &original[..1], 20, false).is_empty());
    let mut log = json!({});
    let decay = balanced(&ctx, 4140, event(20), &original, &mut log);
    let best = decay.first().unwrap();
    assert!(best.exit.tick.abs_diff(4120) <= 6);
    assert_eq!(best.edge.lead, 0);
    assert_eq!(best.edge.finish, ctx.len);
    assert_eq!(best.edge.join + 20 * HOP, best.exit.tick * HOP);
    let mut shorter = Context {
        finish: 4150 * HOP,
        ..ctx
    };
    let estimate = mismatch(&shorter, 4120);
    let mut outside = old.clone();
    outside[4150..].fill(0.3);
    shorter.old = &outside;
    assert_eq!(mismatch(&shorter, 4120), estimate);
    assert!(!distinct(&original, project(4340, 125), 15));
    assert!(distinct(&original, project(4335, 125), 15));
    assert!(ctx.place(event(4350), event(1718)).is_err());
    let mut covered = original.to_vec();
    covered.push(*best);
    assert!(
        balanced(&ctx, 4140, event(20), &covered, &mut log)
            .iter()
            .all(|p| p.exit.tick.abs_diff(best.exit.tick) >= 10)
    );
}
