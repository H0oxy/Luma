"""Frozen R14 decision rules. A surviving probe is a research proposal, never a playback action."""

import equalizer
from landmarks import lift_risks, locate, opening_events, region
from measure import RATE, Render


VARIANTS = (
    "base", "release", "support", "linger", "after_beat", "after_two",
    "preroll", "late_pickup", "tail_support", "tail_swap", "tail_body",
    "tail_body_swap", "upbeat", "upbeat_support", "pulse", "pulse_swap", "eq_carry",
)
TAIL_LIFTS = {"tail_support", "tail_swap", "tail_body", "tail_body_swap", "upbeat_support"}
EQ_VARIANTS = ("base", "eq_carry", "eq_tight")


def protect_accents(accents):
    why = []
    for key, detail in accents.items():
        high = detail.get("high")
        if detail.get("cut", 1) > .05 or not high:
            why.append("unmeasured_" + key)
            continue
        if high["gain"] < -.75:
            why.append("loss_" + key)
        if high["gain"] > 3.1:
            why.append("boost_" + key)
        if high["interference"] > 3:
            why.append("masked_pickup" if key == "pickup" else "masked_final_detail")
    return why


def timing(base: Render, trial: Render):
    a, b = base.metrics, trial.metrics
    prior, now = a["regions"], b["regions"]
    if not prior or not all(prior.values()) or not now or not all(now.values()):
        return ["unmeasured_edge"]
    why = []

    def require(condition, reason):
        if not condition:
            why.append(reason)

    require(trial.plan["first_attack_frame"] / RATE >= .015, "attack_at_frame_zero")
    require(not base.plan.get("matched") or trial.plan.get("landing_pulse_bpm"), "lost_grid")
    require(prior["out"]["gain"] <= -4.5 or prior["out"]["cut"] >= .25, "ending_already_present")
    require(prior["entry"]["gain"] <= -9 or prior["entry"]["cut"] >= .25, "attack_already_present")
    for key in ("out", "body"):
        if key in now:
            t = now[key]
            require(min(t["gain"], t.get("mid_gain", -80)) >= -.75 and t["cut"] <= .05, "ending_loss")
            require(t["interference"] <= 0, "masked_ending")

    tail = now["tail"]
    require(tail["cut"] <= min(.05, prior["tail"]["cut"]), "tail_cut")
    for gain in ("gain", "mid_gain"):
        require(tail.get(gain, -80) >= max(-4., prior["tail"].get(gain, -80) - .25), "tail_loss")
    for key, reason in (("entry", "attack_loss"), ("first", "phrase_loss")):
        require(now[key]["gain"] >= -.75 and now[key]["cut"] <= .05, reason)
        require(now[key]["gain"] <= 3.1, "excess_gain")
    require(now["first"]["interference"] <= -3, "masked_phrase")
    require(now["entry"]["interference"] <= 6, "masked_attack")

    oa, ob = a["overlap"], b["overlap"]
    require(b["limiter"] >= min(-.2, a["limiter"]), "limiter")
    require(ob["center_s"] <= min(.75, oa["center_s"] + .12), "center_overlap")
    require(ob["low"]["similar_s"] <= oa["low"]["similar_s"] + .12, "dual_low")
    require(ob["low"]["cancellation_s"] <= oa["low"]["cancellation_s"] + .05, "phase")
    require(len(b["pulses"]["close_ms"]) <= len(a["pulses"]["close_ms"]), "double_attack")
    require(trial.jump(1000) <= max(7., base.jump(1000) + .5), "step_1s")
    # Only a recorded rest with a detected return can explain a large downward step.
    step = b["steps"][400]
    rest = (
        trial.plan.get("tail_hold_seconds") and step and step["jump"] < 0
        and step["after"][2] - step["before"][2] <= step["jump"] and step["after"][2] < -34
    )
    require(trial.jump(400) <= max(8., base.jump(400) + .5) or rest, "step_400ms")
    require(trial.motion < .85, "added_jump")
    return why


def lifts(name, renders):
    trial = renders[name]
    if name == "support":
        ref = renders["release"]
        a, b = (r.metrics["regions"].get("first", {}) for r in (ref, trial))
        if (trial.jump(1000) >= ref.jump(1000) - 1
                or b.get("interference", 100) >= a.get("interference", 100) - 1):
            return ["unsupported_lift"]
    if name not in TAIL_LIFTS:
        return []
    ref = renders["upbeat" if name == "upbeat_support" else "late_pickup"]
    risks = lift_risks(ref.metrics["onsets"], trial.metrics["onsets"])
    trial.metrics["risk_events"] = risks
    why = ["competing_attack"] if risks else []
    if any(trial.jump(w) >= ref.jump(w) - .5 for w in (400, 1000)):
        why.append("unsupported_tail_lift")
    if name in ("tail_body", "tail_body_swap"):
        twin = renders["tail_swap" if name == "tail_body_swap" else "tail_support"]
        equalizer.check_control(twin, trial, slice(4))
        a, b = (r.metrics["accents"].get("pickup", {}).get("high") for r in (twin, trial))
        if not a or not b or b["interference"] > a["interference"] - 1:
            why.append("no_upper_relief")
    if name in ("tail_swap", "tail_body_swap"):
        twin = renders["tail_body" if name == "tail_body_swap" else "tail_support"]
        equalizer.check_control(twin, trial, slice(2))
        a, b = (r.metrics["overlap"]["low"]["similar_s"] for r in (twin, trial))
        if b > a - .1:
            why.append("no_bass_relief")
    return why


def rank(render, index):
    return (
        len(render.metrics["pulses"]["close_ms"]), round(render.motion, 1),
        round(render.jump(1000), 1), round(render.jump(400), 1), index,
    )


def annotate(renders, outgoing, incoming):
    base = renders["base"]
    marks, details, peaks = locate(outgoing, incoming, base.plan["trailing_frames"])
    for name, render in renders.items():
        for key in ("lead_frames", "trailing_frames"):
            if render.plan[key] > base.plan[key]:
                raise ValueError(f"{name} cuts more source material than the baseline")
        render.metrics["regions"] = {k: region(render, k, v) for k, v in marks.items()}
        render.metrics["accents"] = {k: region(render, k, v, True) for k, v in details.items()}
        if marks and name in TAIL_LIFTS | {"late_pickup", "upbeat"}:
            render.metrics["onsets"] = opening_events(render, marks, details)
    return marks, details, peaks


def compare_eq(renders, outgoing, incoming):
    """Keep this post-study comparison separate. It cannot change the R14 selection."""
    base = renders["base"]
    marks, details, peaks = annotate(renders, outgoing, incoming)
    reasons, comparisons = {}, {}
    for name in EQ_VARIANTS[1:]:
        if name not in renders:
            reasons[name] = ["not_generated"]
            continue
        probe = renders[name]
        hit = probe.plan.get("attack_fraction")
        if hit is None or "eq_carry" not in renders or hit != renders["eq_carry"].plan.get("attack_fraction"):
            raise ValueError("Missing or different reference bass attack")
        if any(base.plan.get(key) != probe.plan.get(key) for key in ("filter_mode", "filter_curve")):
            raise ValueError("Filter changed between EQ captures")
        reasons[name], comparisons[name] = equalizer.evaluate(base, probe)
    return {
        "choice": None, "output": None, "why": reasons, "comparisons": comparisons,
        "markers": marks, "detail_windows": details, "renewed": peaks,
        "probes": {name: r.metrics for name, r in renders.items()},
    }


def choose(renders, outgoing, incoming):
    base = renders["base"]
    marks, details, peaks = annotate(renders, outgoing, incoming)

    reasons = {name: ["not_generated"] for name in VARIANTS if name not in renders}
    options = []
    for index, name in enumerate(VARIANTS[1:-1], 1):
        if name not in renders:
            continue
        trial = renders[name]
        why = timing(base, trial)
        if marks:
            why += protect_accents(trial.metrics["accents"])
            why += lifts(name, renders)
        reasons[name] = sorted(set(why))
        if not why:
            options.append((rank(trial, index), name))

    eq = None
    if "eq_carry" in renders:
        reasons["eq_carry"], eq = equalizer.evaluate(base, renders["eq_carry"])
    fallback = "base" if reasons["eq_carry"] else "eq_carry"
    winner = min(options)[1] if options else fallback
    return {
        "choice": winner, "output": renders[winner].metrics["sha"], "why": reasons,
        "markers": marks, "detail_windows": details, "renewed": peaks, "equalizer": eq,
        "probes": {name: r.metrics for name, r in renders.items()},
    }
