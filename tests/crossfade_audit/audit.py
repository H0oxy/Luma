"""Audit one offline set of pair renders. This command never launches the player or a decoder."""

import argparse
import json
import os
from pathlib import Path
import time

for variable in ("OPENBLAS_NUM_THREADS", "OMP_NUM_THREADS", "MKL_NUM_THREADS", "NUMEXPR_NUM_THREADS"):
    os.environ[variable] = "1"

import intro
from decision import EQ_VARIANTS, VARIANTS, choose, compare_eq
from measure import Render, digest, pcm


def variant_names(eq, opening, tail):
    if sum((eq, opening, tail)) > 1:
        raise ValueError("Choose only one comparison")
    if opening or tail:
        return intro.TAIL_VARIANTS if tail else intro.VARIANTS
    return EQ_VARIANTS if eq else VARIANTS


def audit(pair: Path, baseline: Path, compare_only=False, *, compare_intro=False, compare_tail=False):
    variants = variant_names(compare_only, compare_intro, compare_tail)
    history = 6 if compare_intro or compare_tail else 3
    start = time.perf_counter()
    outgoing, incoming = (pcm(pair / (name + ".s16")) for name in ("outgoing", "incoming"))
    baseline_digest = digest(baseline)
    renders = {}
    manifest = {}
    for name in variants:
        folder = pair / "auditions" / name
        skipped = folder / "skip.json"
        if skipped.exists():
            record = json.loads(skipped.read_text(encoding="utf-8"))
            if (name == "base" or record.get("candidate") != name
                    or record.get("decision") != "ineligible"
                    or any((folder / f).exists() for f in ("mix.json", "mix.s16", "stems.f32", "retimed.s16"))):
                raise ValueError(f"Invalid skip record for {name}")
            manifest[name] = digest(skipped)
            continue
        if name == "base":
            mix = folder / "mix.s16"
            if mix.samefile(baseline) or digest(mix) != baseline_digest:
                raise ValueError("Provide a distinct, byte-identical reference from the unmodified renderer")
        # A late release can put the last strong note outside the earlier
        # three-second observation. Keep the two frozen protocols unchanged.
        render = Render.read(folder, outgoing, incoming, before_seconds=history)
        if compare_intro:
            render.metrics["old_sha"] = intro.stem_digest(folder / "stems.f32", 0)
        if compare_tail:
            render.metrics["new_sha"] = intro.stem_digest(folder / "stems.f32", 1)
        manifest[name] = digest(folder / "mix.json")
        if (folder / "retimed.s16").exists():
            render.metrics["retimed_sha"] = digest(folder / "retimed.s16")
        if name.startswith("eq_") and render.metrics.get("retimed_sha") != renders["base"].metrics.get("retimed_sha"):
            raise ValueError("Retimed source changed between EQ probes")
        renders[name] = render

    measured = time.perf_counter()
    if compare_only:
        result = compare_eq(renders, outgoing, incoming)
        result["protocol"] = "R16"
    elif compare_intro or compare_tail:
        result = intro.compare(renders, outgoing, incoming, decay=compare_tail)
        result["protocol"] = "R18" if compare_tail else "R17"
        result["before_seconds"] = history
    else:
        result = choose(renders, outgoing, incoming)
        result["protocol"] = "R14"
    result["base_sha"] = baseline_digest
    result["sources"] = {s: digest(pair / (s + ".s16")) for s in ("outgoing", "incoming")}
    result["reports"] = manifest
    result["elapsed_s"] = {
        "measure": round(measured - start, 3),
        "decide_and_hash": round(time.perf_counter() - measured, 3),
    }
    return result


def verify(result, saved):
    """Verify a second reading of one capture against a separately retained first audit."""
    if result.get("before_seconds") != saved.get("before_seconds"):
        raise ValueError("Different inspection window")
    for key in ("protocol", "base_sha", "sources", "reports", "choice", "output", "why"):
        if result[key] != saved[key]:
            raise ValueError(f"Different {key} in the saved audit")
    if result["probes"].keys() != saved["probes"].keys():
        raise ValueError("Different probes in the saved audit")
    # Opposite sample errors on the two sides can leave the mix unchanged.
    for name, probe in result["probes"].items():
        for field in ("sha", "retimed_sha", "stem_sha"):
            if probe.get(field) != saved["probes"][name].get(field):
                raise ValueError(f"Different {field} for {name} in the saved audit")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--compare-eq", action="store_true", help="Compare early and tight bass exchanges only")
    mode.add_argument("--compare-intro", action="store_true", help="Audit two offsets at two overlap shapes")
    mode.add_argument("--compare-tail", action="store_true", help="Inspect full entrances and longer decays")
    parser.add_argument("--variants", action="store_true", help="Print LUMA_PAIR_AUDITION and exit")
    parser.add_argument("pair", nargs="?", type=Path, help="Directory containing both PCM edges and auditions")
    parser.add_argument("--baseline", type=Path, help="Original mix.s16 for these inputs")
    group = parser.add_mutually_exclusive_group()
    group.add_argument("--output", type=Path, help="A new decision JSON file")
    group.add_argument("--verify", type=Path, help="An earlier audit of this same capture")
    args = parser.parse_args()
    if args.variants:
        variants = variant_names(args.compare_eq, args.compare_intro, args.compare_tail)
        print(",".join(variants))
        return
    if not (args.pair and args.baseline and (args.output or args.verify)):
        parser.error("Provide the pair directory, --baseline and either --output or --verify")
    if args.output and args.output.exists():
        parser.error("Output already exists")
    try:
        result = audit(args.pair, args.baseline, args.compare_eq,
                       compare_intro=args.compare_intro, compare_tail=args.compare_tail)
        if args.verify:
            verify(result, json.loads(args.verify.read_text(encoding="utf-8")))
        else:
            payload = json.dumps(result, indent=2, allow_nan=False)
            with args.output.open("x", encoding="utf-8") as file:
                file.write(payload + "\n")
    except (OSError, KeyError, TypeError, ValueError, IndexError) as error:
        parser.error(str(error))
    if args.compare_eq or args.compare_intro or args.compare_tail:
        for name, why in result["why"].items():
            print(name, ", ".join(why) or "passed signal checks")
    else:
        print(result["choice"], result["output"])


if __name__ == "__main__":
    main()
