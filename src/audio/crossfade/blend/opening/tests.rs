use super::super::Filter;
use super::*;

#[test]
fn keep_the_existing_filter_state_and_actual_old_samples_on_both_channels() {
    let frames = 3 * RATE + 137;
    let hit = RATE + 50;
    for (mode, direct) in [
        (Filter::HighIn, false),
        (Filter::HighBoth, true),
        (Filter::HighInLowOut, true),
    ] {
        let mut control = Sweep::with_strength(mode, 0.53, 302, 0.68);
        if direct {
            control = control.progressive().unwrap();
        }
        let mut trial = control.clone();
        trial.open_incoming(frames, hit).unwrap();
        trial.meter_opening();
        let step = (trial.points.len() - 1) as f32 / (frames - 1) as f32;
        for i in 0..frames - 1 {
            let q = i as f32 * step;
            let at = q as usize;
            let f = q - at as f32;
            for ch in 0..2 {
                let raw = [
                    if ch == 0 { 0.1 } else { -0.5 },
                    if ch == 0 { -0.7 } else { 0.4 },
                ];
                let a = control.process(raw, ch, at, f);
                let b = trial.process(raw, ch, at, f);
                assert_eq!(trial.state, control.state);
                assert_eq!(b[0], a[0]);
                if i <= hit - RATE * 3 / 10 {
                    assert_eq!(b, a);
                }
                if i >= hit - RATE / 10 {
                    assert_eq!(b[1], raw[1]);
                }
                if i == hit - RATE / 10 - 1 {
                    assert_ne!(b[1], raw[1]);
                }
            }
        }
        let report = trial.opening_report(frames).unwrap();
        assert_eq!(report["dry_from"], hit - RATE / 10);
        assert!(report["difference_energy"].as_f64().unwrap() > 0.);
        assert!(control.opening_report(frames).is_none());
    }
}

#[test]
fn decline_a_finished_or_absent_incoming_highpass() {
    for mut filter in [
        Sweep::shade(101, true, 0.6),
        Sweep::new(Filter::HighOut, 0.5, 101),
        Sweep::new(Filter::LowBoth, 0.5, 101),
        Sweep::new(Filter::HighBoth, 0.16, 101),
    ] {
        assert!(filter.open_incoming(RATE * 4, RATE * 2).is_none());
        assert!(filter.opening.is_none());
    }
    let mut filter = Sweep::new(Filter::HighBoth, 0.5, 101);
    assert!(filter.open_incoming(RATE * 4, RATE / 5).is_none());
    assert!(filter.open_incoming(RATE * 4, 4 * RATE).is_none());
}
