"""Small arithmetic fixtures. No player, audio device, model or recording is needed."""

import json
from pathlib import Path
import tempfile
import unittest

from audit import VARIANTS, audit, verify
from decision import compare_eq, protect_accents, timing
from equalizer import check_control
from intro import VARIANTS as INTRO_VARIANTS, check_decay, check_offsets, omitted, stem_digest
from landmarks import lift_risks, locate, region
from measure import HOP, RATE, Render, align, movement, pcm, processed

import numpy as np


class CaptureTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.base = self.root / "auditions" / "base"
        self.base.mkdir(parents=True)
        for name in VARIANTS[1:]:
            directory = self.base.parent / name
            directory.mkdir()
            skip = {"candidate": name, "decision": "ineligible"}
            (directory / "skip.json").write_text(json.dumps(skip), encoding="utf-8")
        self.ref = self.root / "reference.s16"
        self.plan = {
            "audition": "base", "trailing_frames": 0, "lead_frames": 0, "join_frames": RATE,
            "source_frames": RATE, "output_frames": RATE, "recovery_frames": 0,
        }
        (self.base / "mix.json").write_text(json.dumps(self.plan), encoding="utf-8")
        self.old = np.full((2 * RATE, 2), 300, dtype="<i2")
        self.new = np.full((3 * RATE, 2), -150, dtype="<i2")
        self.old.tofile(self.root / "outgoing.s16")
        self.new.tofile(self.root / "incoming.s16")
        self.stems = np.stack((self.old[:RATE - 1], self.new[:RATE - 1]), axis=1).astype("<f4")
        self.stems.tofile(self.base / "stems.f32")
        self.mix = np.concatenate((self.old[:RATE], self.stems.sum(1), self.new[RATE - 1:])).astype("<i2")
        self.mix.tofile(self.base / "mix.s16")
        self.mix.tofile(self.ref)

    def test_ineligible_set_keeps_reference(self):
        d = audit(self.root, self.ref)
        self.assertEqual(d["choice"], "base")
        self.assertEqual(d["base_sha"], d["output"])
        self.assertEqual(d["probes"]["base"]["error"], 0.)
        self.assertTrue(all(v == ["not_generated"] for v in d["why"].values()))
        verify(d, json.loads(json.dumps(d, allow_nan=False)))

    def test_comparison_has_no_automatic_winner(self):
        tight = self.base.parent / "eq_tight"
        tight.mkdir()
        skip = {"candidate": "eq_tight", "decision": "ineligible"}
        (tight / "skip.json").write_text(json.dumps(skip), encoding="utf-8")
        d = audit(self.root, self.ref, compare_only=True)
        self.assertIsNone(d["choice"])
        self.assertIsNone(d["output"])
        self.assertEqual(d["why"], {"eq_carry": ["not_generated"], "eq_tight": ["not_generated"]})
        verify(d, json.loads(json.dumps(d, allow_nan=False)))

    def test_self_comparison_and_wrong_baseline(self):
        with self.assertRaisesRegex(ValueError, "distinct"):
            audit(self.root, self.base / "mix.s16")
        self.mix[0, 0] += 1
        self.mix.tofile(self.ref)
        with self.assertRaisesRegex(ValueError, "byte-identical"):
            audit(self.root, self.ref)

    def test_ineligible_intro_keeps_costs_without_selecting_a_winner(self):
        for name in INTRO_VARIANTS[1:]:
            path = self.base.parent / name
            path.mkdir()
            skip = {"candidate": name, "decision": "ineligible"}
            (path / "skip.json").write_text(json.dumps(skip), encoding="utf-8")
        d = audit(self.root, self.ref, compare_intro=True)
        self.assertEqual(d["protocol"], "R17")
        self.assertEqual(d["before_seconds"], 6)
        self.assertIsNone(d["choice"])
        self.assertIsNone(d["output"])
        self.assertEqual(d["probes"]["base"]["omitted"]["beginning"]["frames"], 0)
        self.assertEqual(d["why"], {k: ["not_generated"] for k in INTRO_VARIANTS[1:]})
        with self.assertRaisesRegex(ValueError, "one comparison"):
            audit(self.root, self.ref, compare_only=True, compare_intro=True)

    def test_intro_control_requires_both_the_same_clock_and_same_outgoing_audio(self):
        path = self.base / "stems.f32"
        original = stem_digest(path, 0)
        incoming = stem_digest(path, 1)
        self.stems[:, 1] = 777
        self.stems.tofile(path)
        self.assertEqual(original, stem_digest(path, 0))
        self.assertNotEqual(incoming, stem_digest(path, 1))
        a = dict(self.plan, lead_frames=RATE, envelope=[[1., 0.], [0., 1.]])
        b = dict(a, lead_frames=0)
        left = Render(a, 0, 0, {}, {"old_sha": original})
        right = Render(b, 0, 0, {}, {"old_sha": original})
        check_offsets(left, right)
        b["join_frames"] -= 1
        with self.assertRaisesRegex(ValueError, "overlap"):
            check_offsets(left, right)
        b["join_frames"] += 1
        b["envelope"] = [[.1, 0.], [0., 1.]]
        with self.assertRaisesRegex(ValueError, "automation"):
            check_offsets(left, right)
        b["envelope"] = a["envelope"]
        self.stems[-1, 0, 1] += 1
        self.stems.tofile(path)
        right.metrics["old_sha"] = stem_digest(path, 0)
        with self.assertRaisesRegex(ValueError, "outgoing stem"):
            check_offsets(left, right)

    def test_discarded_energy_counts_stereo_and_partial_blocks(self):
        data = np.zeros((25 * HOP, 2), dtype="<i2")
        data[10 * HOP:20 * HOP] = [800, -800]
        data[20 * HOP:] = [1600, -1600]
        result = omitted(data)
        self.assertEqual(result["frames"], 25 * HOP)
        self.assertEqual(result["above_s"], {"-42": .15, "-36": .15, "-30": .05})
        self.assertIsNone(omitted(data[:0])["rms_dbfs"])

    def test_longer_decay_must_retain_the_opening_and_both_controls(self):
        def capture(join, length, skip=0):
            plan = dict(self.plan, join_frames=join, output_frames=length, lead_frames=skip,
                        source_frames=length, trailing_frames=8 * RATE - join - length)
            return Render(plan, 0, 0, {}, {"new_sha": "same"})

        renders = {"base": capture(RATE, 4 * RATE, RATE), "short_intro": capture(5 * RATE, RATE)}
        check_decay(renders)
        renders["hold_tail"] = capture(5 * RATE, 2 * RATE)
        with self.assertRaisesRegex(ValueError, "Incomplete"):
            check_decay(renders)
        power = renders["power_tail"] = capture(5 * RATE, 2 * RATE)
        check_decay(renders)
        power.metrics["new_sha"] = "changed"
        with self.assertRaisesRegex(ValueError, "incoming stem"):
            check_decay(renders)
        power.metrics["new_sha"] = "same"
        power.plan["lead_frames"] = 1
        with self.assertRaisesRegex(ValueError, "source clock"):
            check_decay(renders)
        power.plan["lead_frames"] = 0
        echo = renders["after_echo"] = capture(6 * RATE, RATE)
        with self.assertRaisesRegex(ValueError, "echo control"):
            check_decay(renders)
        echo.plan["last_echo_frame"] = 6 * RATE
        check_decay(renders)

    def test_longer_observation_measures_a_dry_note_outside_the_three_second_window(self):
        plan = dict(self.plan, join_frames=5 * RATE)
        old = np.tile(self.old, (3, 1))
        start = 2 * RATE - 4 * HOP
        old[start:3 * RATE] = np.where(np.arange(3 * RATE - start)[:, None] % 80 < 40, 1600, -1600)
        np.concatenate((old[:4 * RATE], self.mix)).tofile(self.base / "mix.s16")
        (self.base / "mix.json").write_text(json.dumps(plan), encoding="utf-8")
        clip = [1.96, 3.06]
        short = Render.read(self.base, old, self.new)
        longer = Render.read(self.base, old, self.new, before_seconds=6)
        self.assertEqual(region(short, "body", clip), {})
        self.assertEqual(region(longer, "body", clip)["gain"], 0.)
        self.assertEqual(short.metrics["sha"], longer.metrics["sha"])
        self.assertEqual(short.metrics["stem_sha"], longer.metrics["stem_sha"])

    def test_opposite_stem_errors_preserve_mix_but_change_saved_identity(self):
        saved = audit(self.root, self.ref)
        self.stems[19, 0] += 1
        self.stems[19, 1] -= 1
        self.stems.tofile(self.base / "stems.f32")
        changed = audit(self.root, self.ref)
        self.assertEqual(saved["output"], changed["output"])
        with self.assertRaisesRegex(ValueError, "stem_sha"):
            verify(changed, saved)

    def test_incomplete_or_silent_replacement_is_not_a_skip(self):
        (self.base.parent / "release" / "mix.s16").write_bytes(b"")
        with self.assertRaisesRegex(ValueError, "skip"):
            audit(self.root, self.ref)

    def test_missing_probe_requires_explicit_skip(self):
        (self.base.parent / "release" / "skip.json").unlink()
        with self.assertRaises(FileNotFoundError):
            audit(self.root, self.ref)

    def test_one_unit_disagreement_and_non_finite(self):
        self.stems[9, 0, 0] += 1
        with self.assertRaisesRegex(ValueError, "callback"):
            processed(self.stems, self.mix[RATE:2 * RATE - 1])
        self.stems[9, 0, 0] = np.nan
        with self.assertRaisesRegex(ValueError, "Non-finite"):
            processed(self.stems, self.mix[RATE:2 * RATE - 1])

    def test_truncated_frame_and_stems(self):
        (self.base / "stems.f32").write_bytes(b"")
        with self.assertRaisesRegex(ValueError, "stem length"):
            align(self.base, self.plan, self.old, self.new)
        bad = self.root / "bad.s16"
        bad.write_bytes(b"\0\0")
        with self.assertRaisesRegex(ValueError, "Truncated"):
            pcm(bad)

    def test_missing_retiming_or_changed_suffix(self):
        shifted = dict(self.plan, source_frames=RATE - 1, trailing_frames=1)
        with self.assertRaisesRegex(ValueError, "retimed"):
            align(self.base, shifted, self.old, self.new)
        self.new[-1, 0] -= 1
        with self.assertRaisesRegex(ValueError, "suffix"):
            align(self.base, self.plan, self.old, self.new)


def example(**changes):
    plan = {
        "join_frames": RATE, "lead_frames": 0, "source_frames": RATE, "output_frames": RATE, "trailing_frames": 0,
        "recovery_frames": 0, "envelope": [[1., 0., 1., 0., 1., 0.]], "first_attack_frame": 2 * HOP,
        **changes,
    }
    regions = {k: {"gain": 0, "mid_gain": 0, "cut": 0, "interference": -12}
               for k in ("out", "tail", "entry", "first")}
    return Render(plan, 100, 100, {}, {
        "regions": regions, "limiter": 0, "pulses": {"close_ms": []},
        "overlap": {"center_s": .1, "low": {"similar_s": 0., "cancellation_s": 0.}},
        "steps": {w: {"jump": 2., "extra": .1} for w in (400, 1000)},
    })


class RuleTests(unittest.TestCase):
    def test_shared_gain_follows_louder_channel_then_recovers(self):
        stems = np.array([[[32767, 1000], [32767, 0]], [[5000, 1000], [0, 0]]], dtype=np.float32)
        mix = np.array([[32767, 500], [2502, 500]], dtype=np.int16)
        parts, limit, error = processed(stems, mix)
        self.assertAlmostEqual(limit, -6.021, places=3)
        self.assertAlmostEqual(float(parts[1, 0, 1]), 500.4, places=3)
        self.assertLessEqual(error, .501)

    def test_same_direction_source_step_only(self):
        e = np.ones((240, 4))
        e[120:] *= .1
        check = movement(e, 80, 80, 40)
        self.assertEqual((check["jump"], check["extra"]), (-10., 0.))
        e[120:, 3] = 10
        self.assertEqual(movement(e, 80, 80, 40)["extra"], 10.)

    def test_both_edges_must_need_repair(self):
        a, b = example(), example()
        self.assertCountEqual(timing(a, b), ["ending_already_present", "attack_already_present"])
        a.metrics["regions"]["out"]["gain"] = -10.
        a.metrics["regions"]["entry"]["gain"] = -10.
        self.assertFalse(timing(a, b))
        b.plan["first_attack_frame"] = 0
        b.metrics["pulses"]["close_ms"] = [[10, 70]]
        self.assertCountEqual(timing(a, b), ["double_attack", "attack_at_frame_zero"])

    def test_unmeasurable_edges_and_masked_pickup(self):
        silence = np.zeros((5 * RATE, 2), dtype=np.int16)
        self.assertEqual(locate(silence, silence, 0), ({}, {}, {}))
        self.assertEqual(protect_accents({"pickup": {"cut": .1}}), ["unmeasured_pickup"])
        detail = {"cut": 0, "high": {"gain": 0, "interference": 3.2}}
        self.assertEqual(protect_accents({"pickup": detail}), ["masked_pickup"])
        attack = {"old": -17, "new": -18, "margin": -1}
        self.assertEqual(lift_risks({"a": attack}, {"a": {"margin": -2.1}}), ["a"])

    def test_bass_only_probe_cannot_move_faders_or_clock(self):
        a = example()
        b = example(envelope=[[1., 0., 0., 1., 1., 0.]])
        check_control(a, b, slice(2))
        check_control(a, b, slice(4, None))
        with self.assertRaisesRegex(ValueError, "clock"):
            check_control(a, example(lead_frames=1), slice(2))
        b.plan["envelope"][0][1] = .01
        with self.assertRaisesRegex(ValueError, "automation"):
            check_control(a, b, slice(2))

    def test_reject_different_filter_or_missing_attack_reference(self):
        short = np.zeros((RATE, 2), dtype=np.int16)
        probes = {"base": example(), "eq_tight": example(attack_fraction=.5)}
        with self.assertRaisesRegex(ValueError, "reference bass attack"):
            compare_eq(probes, short, short)
        probes["eq_carry"] = example(attack_fraction=.5, filter_mode="high_both")
        with self.assertRaisesRegex(ValueError, "Filter changed"):
            compare_eq(probes, short, short)


if __name__ == "__main__":
    unittest.main()
