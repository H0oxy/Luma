//! A repeated pulse in an omitted opening need not mean every part repeats.
//! Compare the two entrance offsets on both A and the same short release.
use super::{FRAME, HOP, Landing, Plan, RATE, db, eligible, energy};

pub(in crate::audio::crossfade) fn locate(
    base: &Plan,
    tail: &[u8],
    head: &[u8],
) -> Option<Landing> {
    if !eligible(base)
        || base.info["matched"] == true
        || base.retimed.is_some()
        || base.leading < RATE
        || base.frames < 2 * RATE
    {
        return None;
    }
    let missing = head.get(..base.leading.checked_mul(FRAME)?)?;
    // Only spend time on sustained material. Never infer that it is vocal.
    if energy(missing)
        .into_iter()
        .filter(|&v| db(v) > -42.)
        .take(50)
        .count()
        < 50
    {
        return None;
    }
    let mut origin = base.clone();
    origin.leading = 0;
    let edge = super::locate(&origin, tail, head)?;
    // A ramp cannot safely expose a transient at the very first sample.
    if edge.first < 2 * HOP
        || edge.first + RATE / 2 > base.leading
        || edge.finish - edge.join >= base.frames
    {
        return None;
    }
    Some(edge)
}

impl Landing {
    pub(in crate::audio::crossfade) fn intro(
        &self,
        base: &Plan,
        len: usize,
        name: &str,
    ) -> Option<Plan> {
        let mut p = match name {
            "intro_only" => base.clone(),
            "short_only" | "short_intro" => self.variant(base, len, "release")?,
            _ => return None,
        };
        if name == "short_only" {
            // This control retains the old skip. The restored onset is not audible.
            p.leading = base.leading;
            p.info.as_object_mut()?.remove("first_attack_frame");
        } else {
            p.leading = 0;
            // Do not display the old late landmark as the new opening.
            for field in [
                "entry_section",
                "musical_entry",
                "cue_quiet_entry",
                "cue_at",
                "cue_followup",
                "bpm_in",
                "natural_drop_db",
            ] {
                p.info.as_object_mut()?.remove(field);
            }
            p.info["first_attack_frame"] = self.first.into();
        }
        p.info["intro"] = p.offset().into();
        Some(p)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn samples(parts: &[(usize, i16)]) -> Vec<u8> {
        let mut bytes = vec![];
        for &(hops, sample) in parts {
            bytes.extend_from_slice(&sample.to_le_bytes().repeat(hops * HOP * 2));
        }
        bytes
    }

    #[test]
    fn change_only_the_offset_within_each_control() {
        let mut base = Plan::plain(5 * RATE).unwrap();
        base.leading = 3 * RATE;
        base.trailing = RATE;
        base.info["cue_at"] = 4.into();
        let tail = samples(&[(800, 7000), (200, 0)]);
        let head = samples(&[(16, 0), (984, 3000)]);
        let edge = locate(&base, &tail, &head).unwrap();
        let len = tail.len() / FRAME;
        let intro = edge.intro(&base, len, "intro_only").unwrap();
        let short = edge.intro(&base, len, "short_only").unwrap();
        let both = edge.intro(&base, len, "short_intro").unwrap();
        for (x, y) in [(&base, &intro), (&short, &both)] {
            assert_eq!(x.leading, 3 * RATE);
            assert_eq!(y.leading, 0);
            assert_eq!(x.frames, y.frames);
            assert_eq!(x.trailing, y.trailing);
            assert_eq!(x.recovery, y.recovery);
            assert_eq!(x.curve, y.curve);
            assert_eq!(y.info["first_attack_frame"], 16 * HOP);
            assert!(y.info.get("cue_at").is_none());
        }
        assert!(short.frames < base.frames);
        assert!(short.trailing <= base.trailing);
        assert!(short.info.get("first_attack_frame").is_none());
        assert_eq!(base.info["cue_at"], 4);
    }

    #[test]
    fn do_not_reopen_silence_a_locked_pair_or_a_protected_start() {
        let mut base = Plan::plain(5 * RATE).unwrap();
        base.leading = 3 * RATE;
        base.trailing = RATE;
        let tail = samples(&[(800, 7000), (200, 0)]);
        let head = samples(&[(12, 0), (988, 2100)]);
        assert!(locate(&base, &tail, &head).is_some());
        for key in ["matched", "preserve_edges", "mix_reference", "vocal_after"] {
            let mut special = base.clone();
            special.info[key] = true.into();
            assert!(locate(&special, &tail, &head).is_none());
        }
        for source in [
            samples(&[(300, 0), (700, 3000)]),
            samples(&[(1000, 3000)]),
            samples(&[(280, 0), (720, 3000)]),
            vec![],
        ] {
            assert!(locate(&base, &tail, &source).is_none());
        }
    }
}
