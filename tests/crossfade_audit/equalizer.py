"""Audit one bass exchange against the unchanged faders, clocks and upper-band automation."""

import numpy as np

from measure import BANDS, HOP, Render, db, rounded, window


def check_control(base: Render, trial: Render, columns: slice):
    if base.clock != trial.clock:
        raise ValueError("The comparison changes the source or output clock")
    for field in ("tail_support_db", "trailing_frames"):
        if base.plan.get(field) != trial.plan.get(field):
            raise ValueError(f"Different {field} in the control")
    a = [row[columns] for row in base.plan["envelope"]]
    b = [row[columns] for row in trial.plan["envelope"]]
    if not a or any(not row for row in a) or a != b:
        raise ValueError("Uncontrolled automation change")


def reference_hits(base):
    pulses = base.metrics["pulses"]
    collisions = {a for a, _ in pulses["close_ms"]}
    for side, hits in enumerate(pulses["hits_ms"]):
        for t in hits:
            if side == 0 and t in collisions:
                continue
            if -100 <= t <= base.plan["seconds"] * 1000 + 100:
                yield side, t


def strength(render, offset):
    index = render.start + round(offset / 10)
    if index < 0 or index + 10 > len(render.frames["low"]):
        raise ValueError("Reference pulse outside the measured window")
    e = render.frames["low"][index:index + 10].mean(0)
    return [rounded(db(value)) for value in e[:3]]


def attack(render, position):
    event = round(render.start + render.plan["output_frames"] / HOP * position)
    out = {}
    for band in BANDS:
        rows = render.frames[band]
        out[band] = {}
        for offset, length in ((-25, 25), (-10, 10), (-5, 5), (0, 5), (0, 10), (0, 25), (0, 40)):
            lo = event + offset
            if lo < 0 or lo + length > len(rows):
                raise ValueError("Incomplete attack window")
            e = rows[lo:lo + length].mean(0)
            out[band][offset * 10 if offset else length * 10] = {
                "mix": rounded(db(e[2])),
                "old": rounded(db(e[0])),
                "new": rounded(db(e[1])),
                "new_dry": rounded(db(e[4])),
                "phase": rounded(db(e[2]) - db(e[0] + e[1])),
            }
    return out, (event - render.start) * 10


def durations(render):
    out = {}
    for band in BANDS:
        for width in (10, 25, 40):
            energy = window(render.frames[band], width)
            dry = energy[:, 3:5]
            offset = np.arange(len(energy)) - render.start
            both = (offset >= 0) & (offset + width <= render.span)
            both &= db(dry.min(1)) > (-40 if band == "high" else -35)
            gain = db(energy[:, 2]) - db(dry.max(1))
            out[band + str(width * 10)] = {
                "hole": rounded(((gain < -4) & both).sum() * .01),
                "boost": rounded(((gain > 3) & both).sum() * .01),
            }
    return out


def evaluate(base: Render, trial: Render):
    check_control(base, trial, slice(2))
    check_control(base, trial, slice(4, None))
    position = trial.plan["attack_fraction"]
    if not 0 <= position <= 1:
        raise ValueError("Invalid measured bass attack")
    left, time_ms = attack(base, position)
    right, _ = attack(trial, position)
    before, after = durations(base), durations(trial)
    a, b = base.metrics, trial.metrics
    oa, ob = a["overlap"], b["overlap"]
    ca, cb = (len(m["pulses"]["close_ms"]) for m in (a, b))
    why = set()

    def gate(label, larger, smaller, room):
        if larger is not None and smaller is not None and larger > smaller + room:
            why.add(label)

    for side, t in reference_hits(base):
        old, new = strength(base, t), strength(trial, t)
        if side and old[side] >= -34:
            gate("incoming_pulse", old[side], new[side], 1.5)
        if abs(t - time_ms) > 160 and old[2] >= -34:
            gate("neighbor_mix", old[2], new[2], 2.)
    gate("limiter", a["limiter"], b["limiter"], .20)
    gate("double", cb, ca, 0)
    gate("center", ob["center_s"], oa["center_s"], .20)
    gate("dual_low", ob["low"]["similar_s"], oa["low"]["similar_s"], .12)
    gate("spectral_discontinuity", b["spectral"], a["spectral"], .04)
    gate("added_jump", trial.motion, base.motion, .5)
    for band in BANDS:
        gate(band + "_phase", ob[band]["cancellation_s"], oa[band]["cancellation_s"], .06)
        for width in (100, 250, 400):
            key = band + str(width)
            room = .12 if band == "low" else .20
            gate(band + "_hole", after[key]["hole"], before[key]["hole"], room)
            gate(band + "_buildup", after[key]["boost"], before[key]["boost"], .18)
    for width in (400, 1000):
        gate("K" + str(width), trial.jump(width), base.jump(width), .65)
        if a["steps"][width] and b["steps"][width]:
            gate("dip" + str(width), a["steps"][width]["minimum"], b["steps"][width]["minimum"], 1.)
        else:
            why.add("unmeasured_edge")
    for name in ("entry", "out", "first", "tail", "body"):
        prior, now = a["regions"].get(name), b["regions"].get(name)
        if not prior or not now:
            if name != "body" or prior is not None or now is not None:
                why.add("unmeasured_edge")
            continue
        if name in ("tail", "body"):
            if now["gain"] < prior["gain"] - .75:
                why.add("loses_tail")
        else:
            for field in ("gain", "mid_gain"):
                gate(name + "_loss", prior.get(field), now.get(field), .75)
    for key, detail in a["accents"].items():
        old, new = detail.get("high"), b["accents"][key].get("high")
        if old and new and new["gain"] < old["gain"] - .75:
            why.add("high_loss")
    for width in (100, 250, 400):
        old, new = left["low"][width], right["low"][width]
        if old["mix"] > -36:
            gate("low_attack", old["mix"], new["mix"], .75)
        gate("new_attack", old["new"], new["new"], .75)

    def difference(width, field="mix", band="low"):
        return rounded(right[band][width][field] - left[band][width][field])

    delta = {
        "new100": difference(100, "new"), "old100": difference(100, "old"),
        "mix100": difference(100), "mix250": difference(250), "mix400": difference(400),
        "high100": difference(100, band="high"), "mid100": difference(100, band="middle"),
        "before": difference(-100),
        "K400": rounded(trial.jump(400) - base.jump(400)),
        "K1000": rounded(trial.jump(1000) - base.jump(1000)),
    }
    if right["low"][100]["new_dry"] < -30:
        why.add("weak_arrival")
    if delta["new100"] < 1 or delta["old100"] > -1:
        why.add("little_change")
    if min(delta["mix100"], delta["mix250"]) < 0 or delta["mix400"] < -.5:
        why.add("bass_deficit")
    relief = oa["low"]["similar_s"] - ob["low"]["similar_s"]
    if cb >= ca and relief < .10 and delta["mix100"] < 1.5:
        why.add("no_clear_problem_solved")
    return sorted(why), {
        "time_ms": time_ms, "delta": delta, "base": left, "trial": right,
        "low_mix_delta": {w: difference(w) for w in (-250, -100, -50, 50, 100, 250, 400)},
        "duration_base": before, "duration_trial": after,
    }
