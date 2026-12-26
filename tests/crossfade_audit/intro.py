"""Compare a restored opening at two overlap shapes. These probes cannot choose a mix."""

import hashlib

import numpy as np

from decision import annotate, protect_accents, timing
from measure import RATE, db, rounded

VARIANTS = ("base", "intro_only", "short_only", "short_intro")


def outgoing_digest(path):
    """The outgoing stem should be identical before the shared limiter."""
    frames = np.memmap(path, mode="r", dtype="<f4").reshape(-1, 2, 2)
    return hashlib.sha256(frames[:, 0].tobytes()).hexdigest()


def omitted(samples):
    """Count 100 ms stereo blocks, including the actual length of a partial final block."""
    width = RATE // 10
    thresholds = (-42, -36, -30)
    active = {str(floor): 0 for floor in thresholds}
    total = 0.
    for i in range(0, len(samples), width):
        x = samples[i:i + width].astype(np.float64) / 32768
        power = float(np.mean(x * x))
        total += len(x) * power
        for floor in thresholds:
            if db(power) > floor:
                active[str(floor)] += len(x)
    return {
        "frames": len(samples),
        "seconds": rounded(len(samples) / RATE),
        "rms_dbfs": rounded(db(total / len(samples))) if len(samples) else None,
        "above_s": {k: rounded(n / RATE) for k, n in active.items()},
    }


def check_offsets(left, right):
    if left.clock[1] < RATE or right.clock[1] != 0:
        raise ValueError("Missing or unrecovered opening")
    if left.clock[:1] + left.clock[2:] != right.clock[:1] + right.clock[2:]:
        raise ValueError("Restoring the opening also changed the overlap")
    if not left.plan.get("envelope") or left.plan["envelope"] != right.plan.get("envelope"):
        raise ValueError("Restoring the opening changed the automation")
    if not left.metrics.get("old_sha") or left.metrics["old_sha"] != right.metrics.get("old_sha"):
        raise ValueError("Restoring the opening changed the outgoing stem")


def compare(renders, outgoing, incoming):
    base = renders["base"]
    marks, details, peaks = annotate(renders, outgoing, incoming)
    for probe in renders.values():
        join, lead, _, consumed, _ = probe.clock
        probe.metrics["omitted"] = {
            "beginning": omitted(incoming[:lead]),
            "ending": omitted(outgoing[join + consumed:]),
        }
    reasons = {name: ["not_generated"] for name in VARIANTS[1:]}
    if len(renders) > 1:
        if set(renders) != set(VARIANTS):
            raise ValueError("Incomplete intro comparison")
        if any(r.plan.get("matched") or "retimed_sha" in r.metrics for r in renders.values()):
            raise ValueError("Cannot reopen a locked or stretched recording")
        short, restored = renders["short_only"], renders["short_intro"]
        check_offsets(base, renders["intro_only"])
        check_offsets(short, restored)
        if short.clock[1] != base.clock[1] or short.clock[2] >= base.clock[2] or short.clock[0] <= base.clock[0]:
            raise ValueError("Expected the same skip and a shorter, later overlap")
        reasons["intro_only"] = reasons["short_only"] = ["control_only"]
        why = timing(base, restored)
        if marks:
            why.extend(protect_accents(restored.metrics["accents"]))
        reasons["short_intro"] = sorted(set(why))
    return {
        "choice": None, "output": None, "why": reasons,
        "markers": marks, "detail_windows": details, "renewed": peaks,
        "probes": {name: r.metrics for name, r in renders.items()},
    }
