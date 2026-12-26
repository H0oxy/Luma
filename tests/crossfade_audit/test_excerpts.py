"""Small PCM fixtures for the independent listening-file check."""

import hashlib
from pathlib import Path
import tempfile
import unittest
import wave

from excerpts import PRE_ROLL, RATE, SIDE, around_marker, compare, excerpt, gated_level
from measure import FILTERS

import numpy as np
from scipy import signal


class ExcerptTests(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)

    def save(self, name, samples, rate=RATE):
        path = self.root / (name + ".wav")
        with wave.open(str(path), "wb") as target:
            target.setparams((samples.shape[1], 2, rate, 0, "NONE", ""))
            target.writeframes(samples.astype("<i2").tobytes())
        return path

    @staticmethod
    def bass(frames):
        mono = np.rint(3000 * np.sin(2 * np.pi * 80 * np.arange(frames) / RATE)).astype("<i2")
        return np.column_stack((mono, mono))

    def test_absolute_and_relative_gates(self):
        self.assertIsNone(gated_level([1.0] * 3))
        self.assertIsNone(gated_level([1e-10] * 4))
        self.assertAlmostEqual(gated_level([1.0] * 4), -.691)
        # One loud block contributes to four overlapping windows of equal power.
        values = [1e-4] * 12 + [1.0] + [1e-4] * 12
        self.assertAlmostEqual(gated_level(values), -.691 + 10 * np.log10((1 + 3e-4) / 4))

    def test_matching_whole_levels_can_hide_opposite_local_changes(self):
        # Include the complete filter tail in each period so the expected
        # ratio is exactly 2:1 on both sides, even after K weighting.
        half = self.bass(3 * RATE)
        periods = half.reshape(3, RATE, 2)
        periods[:, -RATE // 10:] = 0
        periods[:, :RATE // 10] = 0
        a = self.save("up", np.vstack((half, 2 * half)))
        b = self.save("down", np.vstack((2 * half, half)))
        result = compare(a, b, 3, 3)
        self.assertFalse(result["same_pcm"])
        self.assertLess(abs(result["y_minus_x"]["integrated_lufs"]), .01)
        self.assertAlmostEqual(result["x"]["k_change_db"], 6.0206, delta=.01)
        self.assertAlmostEqual(result["y"]["k_change_db"], -6.0206, delta=.01)

    def test_filter_runs_continuously_across_a_bass_level_change(self):
        half = self.bass(3 * RATE)
        sound = np.vstack((2 * half, half))
        p = self.save("continuous", sound)
        # The state of the low-frequency filter persists past the change.
        # Compare with filtering the whole file once, including its initial transient.
        weighted = signal.sosfilt(FILTERS["K"], sound.astype(np.float64), axis=0)
        old = np.mean(weighted[RATE:3 * RATE] ** 2)
        new = np.mean(weighted[3 * RATE:5 * RATE] ** 2)
        self.assertAlmostEqual(excerpt(p, 3)["k_change_db"], 10 * np.log10(new / old), places=4)

    def test_pcm_identity_and_gain_include_partial_end(self):
        samples = self.bass(5 * RATE + 17)
        a = self.save("a", samples)
        b = self.save("b", 2 * samples)
        self.assertTrue(compare(a, a, 2.5, 3)["same_pcm"])
        result = compare(a, b, 2.5, 3)
        self.assertEqual(result["x"]["pcm_sha256"], hashlib.sha256(samples.tobytes()).hexdigest())
        self.assertEqual(result["y"]["marker_frame"], 3 * RATE)
        self.assertEqual(result["x"]["active_bass_ms"], 4000)
        self.assertEqual(result["x"]["mono_loss_over_3db_ms"], 0)
        for difference in result["y_minus_x"].values():
            self.assertAlmostEqual(difference, 6.0206, delta=.001)

    def test_opposite_channels_and_inactive_bass(self):
        sound = self.bass(PRE_ROLL + SIDE * 2)
        sound[:, 1] *= -1
        self.assertEqual(around_marker(sound)["mono_loss_over_3db_ms"], 4000)
        blank = around_marker(np.zeros_like(sound))
        self.assertEqual(blank["active_bass_ms"], 0)
        self.assertIsNone(blank["worst_mono_loss_db"])

    def test_silence_is_not_a_loudness_match(self):
        silent = self.save("silent", np.zeros((5 * RATE, 2), dtype="<i2"))
        active = self.save("active", self.bass(5 * RATE))
        result = compare(silent, active, 2.5, 3)
        self.assertIsNone(result["x"]["integrated_lufs"])
        self.assertIsNone(result["y_minus_x"]["integrated_lufs"])

    def test_no_padding_or_implicit_rate_conversion(self):
        x = self.bass(5 * RATE)
        for p in (self.save("mono", x[:, :1]), self.save("wrong-rate", x, 48000)):
            with self.assertRaisesRegex(ValueError, "stereo"):
                excerpt(p, 2.5)
        path = self.save("normal", x)
        for seconds in (-1, float("nan"), float("inf"), 2.5 - 1 / RATE, 3 + 1 / RATE):
            with self.assertRaises(ValueError):
                excerpt(path, seconds)
        path.write_bytes(path.read_bytes()[:-1])
        with self.assertRaisesRegex(ValueError, "Truncated"):
            excerpt(path, 3)


if __name__ == "__main__":
    unittest.main()
