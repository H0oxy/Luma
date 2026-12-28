use super::super::{Plan, RATE};
use super::*;

fn event(tick: usize, kind: &'static str) -> Event {
    Event {
        tick,
        kind,
        pulses: 0,
        period: None,
    }
}

#[test]
fn an_isolated_pickup_cannot_replace_the_foreground() {
    let mut x = vec![0.; 650];
    x[10..20].fill(0.01);
    x[400..].fill(0.01);
    assert!(!supported(&x, 10));
    x[20..50].fill(0.001);
    assert!(!supported(&x, 10));
    x[100..120].fill(0.001);
    assert!(supported(&x, 10));
    assert!(!supported(&x, 610));
}

#[test]
fn a_long_hole_traversing_the_end_is_not_a_quiet_pickup() {
    let plan = Plan::plain(RATE * 3).unwrap();
    let mut old = vec![0.01; 2000];
    old[1550..].fill(1e-8);
    let mut new = vec![0.001; 750];
    new[100..140].fill(1e-8);
    let low = vec![1e-8; 2000];
    let mut ctx = Context {
        base: &plan,
        len: 2000 * HOP,
        finish: 2000 * HOP,
        last: 1600,
        first: 5,
        old: &old,
        new: &new,
        low_a: &low,
        low_b: &low,
    };
    let point = ctx
        .place(event(1550, "decline_edge"), event(5, "first"))
        .unwrap();
    assert!(!covered(&ctx, point));
    let mut short = new.clone();
    short[139] = 0.001;
    ctx.new = &short;
    assert!(covered(&ctx, point));
    let mut after = vec![0.001; 750];
    after[440..485].fill(1e-8);
    ctx.new = &after;
    assert!(!covered(&ctx, point));
    let mut quiet_start = short.clone();
    quiet_start[..5].fill(0.);
    let mut tail = old.clone();
    tail[1510..].fill(0.);
    ctx.new = &quiet_start;
    ctx.old = &tail;
    assert!(!covered(&ctx, point));
}

#[test]
fn require_local_grid_and_an_audible_tail_before_projecting_a_neighbor() {
    let mut plan = Plan::plain(RATE * 3).unwrap();
    plan.info["bpm_out"] = 120.into();
    let old = vec![0.002; 2000];
    let new = vec![0.003; 1500];
    let mut low = vec![1e-8; old.len()];
    let incoming = vec![0.002; new.len()];
    low[1799..1807].fill(0.02);
    let mut ctx = Context {
        base: &plan,
        len: old.len() * HOP,
        finish: old.len() * HOP,
        last: 1900,
        first: 5,
        old: &old,
        new: &new,
        low_a: &low,
        low_b: &incoming,
    };
    assert!(neighbor(&ctx, &[event(1850, "phrase_end")]).is_none());
    let mut grid = [event(1850, "pulse"), event(1830, "phrase_end")];
    assert!(neighbor(&ctx, &grid).is_none());
    grid[1].pulses = 3;
    grid[1].period = Some(100.);
    assert!(neighbor(&ctx, &grid).is_none());
    grid[1].period = Some(50.);
    let next = neighbor(&ctx, &grid).unwrap();
    assert_eq!(next.tick, 1900);
    assert_eq!(next.period, None);
    let mut returning = low.clone();
    returning[1880..1890].fill(0.02);
    ctx.low_a = &returning;
    assert!(neighbor(&ctx, &grid).is_none());
    ctx.low_a = &low;
    ctx.last = 1860;
    assert!(neighbor(&ctx, &grid).is_none());
    ctx.last = 1900;
    let flat = vec![0.00001; old.len()];
    ctx.low_a = &flat;
    assert!(neighbor(&ctx, &grid).is_none());
    ctx.low_a = &low;
    ctx.low_b = &flat;
    assert!(neighbor(&ctx, &grid).is_none());
}
