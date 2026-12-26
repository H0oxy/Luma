"""Reconstruct the callback output and measure one transition. All clocks count stereo frames."""

from dataclasses import dataclass
from itertools import product
from pathlib import Path
import hashlib
import json

import numpy as np
from scipy import fft, signal


RATE = 44_100
HOP = RATE // 100
BANDS = ("low", "middle", "high")
FILTERS = {
    "full": None,
    "low": np.vstack([
        signal.butter(2, 25, "high", fs=RATE, output="sos"),
        signal.butter(2, 130, "low", fs=RATE, output="sos"),
        signal.butter(2, 130, "low", fs=RATE, output="sos"),
    ]),
    "middle": signal.butter(2, [200, 2500], "band", fs=RATE, output="sos"),
    "high": signal.butter(2, 2500, "high", fs=RATE, output="sos"),
    "K": np.array([
        [1.530841230050348, -2.65097999515473, 1.169079079921587, 1, -1.66365511325602, .712595428073225],
        [1, -2, 1, 1, -1.989169673629796, .989199035787039],
    ]),
}
CLOCK = ("join_frames", "lead_frames", "output_frames", "source_frames", "recovery_frames")


def digest(path: Path) -> str:
    with path.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def pcm(path: Path) -> np.ndarray:
    if path.stat().st_size % 4:
        raise ValueError(f"Truncated stereo frame in {path}")
    return np.memmap(path, mode="r", dtype="<i2").reshape(-1, 2)


def db(power):
    return 10 * np.log10(np.maximum(1e-10, power))


def rounded(value) -> float:
    return round(float(value), 3)


def window(x, width):
    sums = np.pad(np.cumsum(x, axis=0, dtype=np.float64), ((1, 0), (0, 0)))
    return (sums[width:] - sums[:-width]) / width


def clip(audio, start, count):
    """Align the dry signal and account for silence beyond either recording."""
    result = np.zeros((count, 2), dtype=np.float32)
    lo, hi = max(start, 0), min(start + count, len(audio))
    if hi > lo:
        result[lo - start:hi - start] = audio[lo:hi]
    return result


def processed(stems, mix):
    if not np.isfinite(stems).all():
        raise ValueError("Non-finite stem sample")
    combined = stems.sum(1)
    peak = np.max(np.abs(combined), axis=1)
    gain = np.ones_like(peak)
    active = np.flatnonzero(peak > 32767)
    one = np.float32(1)
    ceiling = np.float32(32767) / np.maximum(one, peak)
    # Match the callback's f32 attack and recovery. Jump over stretches at unity.
    pos = 0
    while pos < len(active):
        i = active[pos]
        last = one
        while i < len(gain):
            last = min(one, last + np.float32(.0004), ceiling[i])
            if last == one:
                break
            gain[i] = last
            i += 1
        pos = active.searchsorted(i, side="right")
    error = np.max(np.abs(mix - combined * gain[:, None]))
    if not np.isfinite(error) or error > .501:
        raise ValueError(f"Stem sum disagrees with the callback by {error} sample units")
    return stems * gain[:, None, None], rounded(20 * np.log10(gain.min())), rounded(error)


def align(folder, plan, outgoing, incoming, *, before_seconds=3):
    join, lead, length, consumed, recovery = (plan[key] for key in CLOCK)
    tail = plan["trailing_frames"]
    if min(join, lead, recovery, tail) < 0 or min(length, consumed) < 2:
        raise ValueError("Invalid source clock")
    if join + consumed + tail != len(outgoing) or lead + length + recovery + RATE > len(incoming):
        raise ValueError("Source clock exceeds the input")
    mix = pcm(folder / "mix.s16")
    if len(mix) != join + len(incoming) - lead or not np.array_equal(mix[:join], outgoing[:join]):
        raise ValueError("Mix length or outgoing prefix changed")
    end = join + length + recovery
    if not np.array_equal(mix[end:], incoming[lead + length + recovery:]):
        raise ValueError("Incoming suffix changed after gain recovery")

    if before_seconds not in (3, 6):
        raise ValueError("Unsupported inspection window")
    start = min(before_seconds * 100, join // HOP)
    before = start * HOP
    after = min(len(mix) - join, max(10 * RATE, length + max(3 * RATE, recovery + RATE)))
    count = before + after // HOP * HOP
    output = clip(mix, join - before, count)
    a = clip(outgoing, join - before, count)
    b = clip(incoming, lead - before, count)
    stop = before + length
    retimed = folder / "retimed.s16"
    if retimed.exists():
        aligned = pcm(retimed)
        if len(aligned) != length:
            raise ValueError("Incorrect retimed length")
        a[before:stop] = aligned
        a[stop:] = clip(outgoing, join + consumed, count - stop)
    elif length != consumed:
        raise ValueError("Missing retimed source")

    path = folder / "stems.f32"
    if path.stat().st_size != (length - 1) * 16:
        raise ValueError("Incorrect stem length")
    stems = np.fromfile(path, dtype="<f4").reshape(-1, 2, 2)
    wet, limit, error = processed(stems, output[before:stop - 1])
    old, new = np.zeros_like(output), np.zeros_like(output)
    old[:before] = output[:before]
    new[stop - 1:] = output[stop - 1:]
    old[before:stop - 1], new[before:stop - 1] = wet[:, 0], wet[:, 1]
    unity = a + b
    unity[:before], unity[stop:] = a[:before], b[stop:]
    return np.stack((old, new, output, a, b, unity), axis=1) / 32768, start, limit, error


def powers(audio):
    """10 ms stereo powers of two processed sides, mix, two aligned originals and unity sum."""
    n = len(audio) // HOP
    result = {}
    for band, sos in FILTERS.items():
        data = audio[:, 2:] if band == "K" else audio
        y = data if sos is None else signal.sosfilt(sos, data, axis=0).astype(np.float32)
        result[band] = np.mean((y * y).reshape(n, HOP, -1, 2), axis=(1, 3))
        if band == "middle":
            mono = y[:, :2].mean(2)
            result["center"] = np.mean((mono * mono).reshape(n, HOP, 2), axis=1)
    return result


def spectral_change(audio, start, span):
    """95th percentile of 60 ms spectral dissimilarity in the actual stereo mix."""
    n = 4096
    edges = np.geomspace(26, 15800, 110)
    bins = np.clip(np.searchsorted(np.fft.rfftfreq(n, 1 / RATE), edges), 1, n // 2)
    unique = np.unique(bins)
    indices = np.searchsorted(unique, bins[:-1])
    hann = np.hanning(n).astype(np.float32)
    padded = np.pad(audio[:, 2], ((n // 2, n // 2), (0, 0)))
    frames = np.lib.stride_tricks.sliding_window_view(padded, n, axis=0)[::2 * HOP]
    energy = []
    for i in range(0, len(frames), 32):
        power = np.abs(fft.rfft(frames[i:i + 32] * hann, workers=1)) ** 2
        bank = np.add.reduceat(power.mean(axis=1), unique, axis=-1)
        energy.append(bank[:, indices] * (2 / (n * np.sum(hann ** 2))))
    magnitude = np.sqrt(np.concatenate(energy)[:, np.r_[True, np.diff(indices) > 0]])
    norm = np.sqrt((magnitude ** 2).sum(1))
    unit = magnitude / np.maximum(norm[:, None], 1e-8)
    delta = 1 - (unit[3:] * unit[:-3]).sum(1)
    times = np.arange(len(delta)) * 2 + 3 - start
    valid = (times >= -10) & (times <= span + 10) & (norm[3:] > .005) & (norm[:-3] > .005)
    return round(float(np.quantile(delta[valid], .95)), 5) if valid.any() else None


def movement(k_power, start, span, width):
    """Compare the largest signed adjacent change to both original sources at that instant."""
    energy = window(k_power, width)
    pre, post = energy[:-width], energy[width:]
    times = np.arange(len(pre)) + width - start
    inside = (times >= -10) & (times <= span + 10)
    valid = inside & (db(np.maximum(pre[:, 0], post[:, 0])) > -42)
    if not valid.any():
        return None
    changes = db(post) - db(pre)
    i = np.where(valid, np.abs(changes[:, 0]), -1).argmax()
    centers = np.arange(len(energy)) + width / 2 - start
    values = db(energy[(centers >= 0) & (centers <= span), 0])
    jump = rounded(changes[i, 0])
    natural = rounded(changes[i, 3]) * (1 if jump > 0 else -1)
    return {
        "time_ms": int(times[i] * 10),
        "jump": jump,
        "extra": rounded(max(0, abs(jump) - max(0, natural))),
        "minimum": rounded(values.min()) if values.size else None,
        "before": [rounded(v) for v in db(pre[i])],
        "after": [rounded(v) for v in db(post[i])],
    }


def activity(frames, start, span):
    result = {}
    for band in BANDS:
        e = window(frames[band], 10)[start:start + span]
        active = (db(e[:, :2]) > (-39 if band == "high" else -34)).all(axis=1)
        both = active & (np.abs(db(e[:, 0]) - db(e[:, 1])) < 7)
        phase = db(e[:, 2]) - db(e[:, 0] + e[:, 1])
        result[band] = {
            "similar_s": rounded(both.sum() * .01),
            "cancellation_s": rounded((phase[both] < -2.5).sum() * .01),
        }
    middle = window(frames["middle"][:, :2], 12)[start:start + span]
    center = window(frames["center"], 12)[start:start + span]
    common = ((db(center) > -35) & (center > .65 * middle)).all(1)
    result["center_s"] = rounded(common.sum() * .01)
    return result


def rises(low, start, span):
    levels = window(low, 8)
    hits = []
    for side in (0, 1):
        steps = db(levels[8:, side]) - db(levels[:-8, side])
        peaks = signal.find_peaks(steps, distance=14, height=5)[0] + 8
        hits.append([
            int(i - start) * 10 for i in peaks
            if start - 20 <= i <= start + span + 20
            and db(levels[i, side]) > -32 and db(levels[i, 2]) > -34
            and db(levels[i, side]) >= db(levels[i, 2]) - 9
        ])
    close = [[i, j] for i, j in product(*hits) if 40 <= abs(i - j) <= 160]
    return {"hits_ms": hits, "close_ms": close}


@dataclass
class Render:
    plan: dict
    start: int
    span: int
    frames: dict
    metrics: dict

    @property
    def clock(self):
        return tuple(self.plan[key] for key in CLOCK)

    @property
    def motion(self):
        return max(step["extra"] if step else 100. for step in self.metrics["steps"].values())

    def jump(self, width):
        step = self.metrics["steps"][width]
        return abs(step["jump"]) if step else 0.

    @classmethod
    def read(cls, folder: Path, outgoing, incoming, *, before_seconds=3):
        plan = json.loads((folder / "mix.json").read_text(encoding="utf-8"))
        if plan["audition"] != folder.name:
            raise ValueError(f"Incorrect probe name in {folder}")
        audio, start, limit, error = align(folder, plan, outgoing, incoming, before_seconds=before_seconds)
        span = round(plan["output_frames"] / HOP)
        frames = powers(audio)
        steps = {w: movement(frames["K"], start, span, w // 10) for w in (400, 1000)}
        return cls(plan, start, span, frames, {
            "sha": digest(folder / "mix.s16"),
            "stem_sha": digest(folder / "stems.f32"),
            "limiter": limit,
            "error": error,
            "steps": steps,
            "overlap": activity(frames, start, span),
            "pulses": rises(frames["low"], start, span),
            "spectral": spectral_change(audio, start, span),
        })
