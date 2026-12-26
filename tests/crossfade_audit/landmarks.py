"""Source-clock checks independent of the Rust generator, track labels and listener ratings."""

import numpy as np
from scipy import signal

from measure import FILTERS, HOP, RATE, Render, db, rounded, window


def levels(samples, width, band="full"):
    x = samples.astype(np.float32) / 32768
    if FILTERS[band] is not None:
        x = signal.sosfilt(FILTERS[band], x, axis=0)
    count = len(x) // HOP
    power = np.mean(x[:count * HOP].reshape(count, 2 * HOP) ** 2, axis=1)
    return db(np.convolve(power, np.ones(width) / width, "valid"))


def refreshed_end(outgoing, frame):
    # A quiet articulation can occur much later than the final strong note.
    start = max(0, frame - 550)
    end = frame - start
    peaks = {}
    for band in ("full", "middle", "high"):
        e = levels(outgoing[start * HOP:], 10, band)
        limit = max(-48, np.percentile(e[:end - 10], 75) - 23)
        hits = signal.find_peaks(e[10:] - e[:-10], distance=14, height=5)[0] + 10
        peaks[band] = [rounded((i + start) * .01) for i in hits if i >= end and e[i] > limit]
    return peaks


def pickup(incoming, entry):
    at = round(entry * 100)
    if at < 15:
        return None
    e = levels(incoming[:(at + 450) * HOP], 5, "high")
    floor = max(-50, float(np.percentile(e[at:at + 250], 70)) - 25)
    early = np.flatnonzero(e[:at - 10] >= floor)
    if not early.size or not np.all(e[early[0]:early[0] + 5] >= floor - 3):
        return None
    return [rounded((early[0] + 2) / 100), rounded(at / 100)]


def locate(outgoing, incoming, trailing):
    """Mark the body and softer ending separately. All returned times use source seconds."""
    if len(outgoing) < 4 * RATE or len(incoming) < 3 * RATE:
        return {}, {}, {}
    tail = levels(outgoing, 10)
    head = levels(incoming, 10)
    foreground = levels(outgoing, 16)
    end = (len(outgoing) - trailing) // HOP
    ref = foreground[max(0, end - 1200):max(0, end - 110)]
    if len(ref) < 300:
        return {}, {}, {}
    last = np.flatnonzero(tail > max(-36., float(np.percentile(tail[-1200:], 75) - 10)))
    first = np.flatnonzero(head > max(-39., float(np.percentile(head[:800], 75) - 14)))
    strong = np.flatnonzero(foreground >= max(-34., float(np.percentile(ref, 65)) - 4.5))
    if not last.size or not first.size or not strong.size or strong[-1] < 110:
        return {}, {}, {}
    release, entry = (int(last[-1]) + 5) * .01, (int(first[0]) + 5) * .01
    body = round((int(strong[-1]) + 8) * .01, 2)
    if body < release - 3.50:
        return {}, {}, {}
    marks = {
        "tail": [release - 1.10, release],
        "out": [round(body - 1.10, 2), body],
        "entry": [entry, entry + .15],
        "first": [entry, entry + 1.15],
    }
    peaks = refreshed_end(outgoing, round(body * 100))
    final = max([body] + [rounded(t + .12) for row in peaks.values() for t in row])
    if final > body:
        marks["body"] = marks["out"]
        marks["out"] = [rounded(final - 1.10), final]
    details = {}
    early = pickup(incoming, entry)
    if early:
        details["pickup"] = early
    if peaks["high"]:
        t = peaks["high"][-1]
        details["consonant_or_hit"] = [t, t + .10]
    return marks, details, peaks


def region(render: Render, name, interval, detailed=False):
    a, b = interval
    join, lead, _, consumed, _ = render.clock
    side = int(name in ("entry", "first", "pickup"))
    offset = (lead if side else join) / RATE
    skipped = offset - a if side else b - (join + consumed) / RATE
    cut = rounded(np.clip(skipped / (b - a), 0, 1))
    if cut >= .9999 and not detailed:
        return {"cut": cut, "gain": -80., "interference": 80.}
    start = render.start + round((a - offset) * 100)
    stop = render.start + round((b - offset) * 100)
    result = {"cut": cut}
    if 0 <= start < stop <= len(render.frames["full"]):
        for band in ("full", "middle", "high"):
            energy = render.frames[band][start:stop].mean(0)
            dry = db(energy[3 + side])
            if dry >= -60:
                result[band] = {
                    "dry": rounded(dry),
                    "gain": rounded(db(energy[side]) - dry),
                    "interference": rounded(db(energy[1 - side]) - db(energy[side])),
                    "mix": rounded(db(energy[2])),
                }
    if detailed:
        return result
    if "full" not in result or "middle" not in result:
        return {}
    return {
        "cut": cut, "gain": result["full"]["gain"],
        "mid_gain": result["middle"]["gain"], "interference": result["middle"]["interference"],
    }


def opening_events(render: Render, marks, details):
    """Measure the same 40 ms events before and after a lift of the old tail."""
    zero = render.start - round(render.plan["lead_frames"] / HOP)
    end = round((marks["entry"][0] + .5) * 100)
    begin = max(0, round(details.get("pickup", marks["entry"])[0] * 100) - 10)
    events = {}
    for band in ("high", "middle", "low"):
        energy = window(render.frames[band], 4)
        dry = db(energy[:, 4])
        peaks = signal.find_peaks(dry[4:] - dry[:-4], distance=8, height=4)[0] + 4
        for i in peaks:
            if begin <= i - zero <= end and dry[i] >= -45:
                a, b = db(energy[i, 0]), db(energy[i, 1])
                events[f"{band}/{i - zero}"] = {
                    "old": rounded(a), "new": rounded(b), "margin": rounded(b - a),
                }
    return events


def lift_risks(reference, test):
    conflicts = []
    for key, prior in reference.items():
        now = test.get(key)
        if not now:
            conflicts.append(key)
        elif min(prior["old"], prior["new"]) >= -45 and abs(prior["margin"]) <= 6:
            if now["margin"] < min(prior["margin"] - 1, 3):
                conflicts.append(key)
    return conflicts
