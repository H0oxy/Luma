"""Compare a restored opening at two overlap shapes. These probes cannot choose a mix."""

import hashlib

import numpy as np

from decision import annotate, protect_accents, timing
from measure import RATE, db, rounded

VARIANTS = ("base", "intro_only", "short_only", "short_intro")
TAIL_VARIANTS = ("base", "short_intro", "hold_tail", "power_tail", "after_echo")


def stem_digest(path, side):
    """Keep the other stem identical before the shared limiter."""
    frames = np.memmap(path, mode="r", dtype="<f4").reshape(-1, 2, 2)
    return hashlib.sha256(frames[:, side].tobytes()).hexdigest()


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


def check_decay(renders):
    base = renders["base"]
    if "short_intro" not in renders:
        raise ValueError("Missing full opening control")
    ref = renders["short_intro"]
    for name, trial in renders.items():
        if name == "base":
            continue
        if trial.clock[1] or trial.clock[0] <= base.clock[0] or trial.clock[2] > base.clock[2]:
            raise ValueError("Invalid restored source clock")
        if name != "short_intro" and trial.plan["trailing_frames"] >= ref.plan["trailing_frames"]:
            raise ValueError("Longer decay did not restore any tail")
    if len(renders) == 2:
        return
    if "hold_tail" not in renders or "power_tail" not in renders:
        raise ValueError("Incomplete decay comparison")
    hold, power = renders["hold_tail"], renders["power_tail"]
    if hold.clock != power.clock or ref.clock[0] != hold.clock[0]:
        raise ValueError("Decay comparison changed a source clock")
    if not hold.metrics.get("new_sha") or hold.metrics["new_sha"] != power.metrics.get("new_sha"):
        raise ValueError("Decay comparison changed the incoming stem")
    if "after_echo" in renders:
        echo = renders["after_echo"]
        if (echo.clock[0] <= hold.clock[0] or echo.plan.get("last_echo_frame") is None
                or echo.plan["trailing_frames"] != hold.plan["trailing_frames"]):
            raise ValueError("Invalid delayed echo control")


def compare(renders, outgoing, incoming, *, decay=False):
    base = renders["base"]
    marks, details, peaks = annotate(renders, outgoing, incoming)
    for probe in renders.values():
        join, lead, _, consumed, _ = probe.clock
        probe.metrics["omitted"] = {
            "beginning": omitted(incoming[:lead]),
            "ending": omitted(outgoing[join + consumed:]),
        }
    variants = TAIL_VARIANTS if decay else VARIANTS
    reasons = {name: ["not_generated"] for name in variants[1:]}
    if len(renders) > 1:
        if any(r.plan.get("matched") or "retimed_sha" in r.metrics for r in renders.values()):
            raise ValueError("Cannot reopen a locked or stretched recording")
        if decay:
            check_decay(renders)
        else:
            if set(renders) != set(VARIANTS):
                raise ValueError("Incomplete intro comparison")
            short = renders["short_only"]
            check_offsets(base, renders["intro_only"])
            check_offsets(short, renders["short_intro"])
            if short.clock[1] != base.clock[1] or short.clock[2] >= base.clock[2] or short.clock[0] <= base.clock[0]:
                raise ValueError("Expected the same skip and a shorter, later overlap")
            reasons["intro_only"] = reasons["short_only"] = ["control_only"]
        for name in variants[1:]:
            if name in renders and reasons[name] != ["control_only"]:
                trial = renders[name]
                why = timing(base, trial)
                if marks:
                    why.extend(protect_accents(trial.metrics["accents"]))
                reasons[name] = sorted(set(why))
    return {
        "choice": None, "output": None, "why": reasons,
        "markers": marks, "detail_windows": details, "renewed": peaks,
        "probes": {name: r.metrics for name, r in renders.items()},
    }
