"""Measure two listening WAVs without a decoder, player, model or original stems."""

import argparse
import hashlib
import json
import math
import os
from pathlib import Path
import wave

for variable in ("OPENBLAS_NUM_THREADS", "OMP_NUM_THREADS", "MKL_NUM_THREADS", "NUMEXPR_NUM_THREADS"):
    os.environ[variable] = "1"

import numpy as np
from scipy import signal

from measure import FILTERS, RATE


BLOCK = RATE // 10
SIDE = 2 * RATE
PRE_ROLL = RATE // 2


def gated_level(block_power):
    """Stereo K-weighted channel sum in 100 ms blocks, including only complete 400 ms windows."""
    if len(block_power) < 4:
        return None
    windows = np.convolve(block_power, np.full(4, .25), mode="valid")
    above = windows[windows > 10 ** ((-70 + .691) / 10)]
    if not above.size:
        return None
    kept = above[above > above.mean() / 10]
    return float(-.691 + 10 * np.log10(kept.mean()))


def levels(x):
    return 10 * np.log10(np.maximum(1e-14, x))


def around_marker(pcm):
    """Use a separate filter state so the same event can be checked in unequal excerpts."""
    if pcm.shape != (PRE_ROLL + SIDE * 2, 2):
        raise ValueError("An event needs 500 ms of pre-roll plus two full seconds on each side")
    stereo = pcm.astype(np.float64) / 32768
    weighted = signal.sosfilt(FILTERS["K"], stereo, axis=0)[PRE_ROLL:]
    halves = np.mean(np.square(weighted).reshape(2, -1), axis=1)
    before, after = levels(halves)
    bass = signal.sosfilt(FILTERS["low"], stereo, axis=0)[PRE_ROLL:].reshape(-1, BLOCK, 2)
    power = levels(np.mean(np.square(bass), axis=(1, 2)))
    fold = levels(np.mean(np.square(bass.mean(axis=2)), axis=1))
    # A quiet band cannot supply reliable evidence about phase.
    active = power > -42
    loss = power[active] - fold[active]
    return {
        "k_before_db": round(float(before), 4),
        "k_after_db": round(float(after), 4),
        "k_change_db": round(float(after - before), 4),
        "active_bass_ms": 100 * int(active.sum()),
        "mono_loss_over_3db_ms": 100 * int((loss > 3).sum()),
        "worst_mono_loss_db": round(float(loss.max()), 4) if loss.size else None,
    }


def excerpt(path: Path, seconds: float):
    if not math.isfinite(seconds) or seconds < 0:
        raise ValueError("The event must be a nonnegative, finite time")
    event = round(seconds * RATE)
    checksum = hashlib.sha256()
    state = np.zeros((len(FILTERS["K"]), 2, 2))
    powers = []
    with wave.open(str(path), "rb") as wav:
        if (wav.getframerate(), wav.getnchannels(), wav.getsampwidth(), wav.getcomptype()) != (RATE, 2, 2, "NONE"):
            raise ValueError("Expected 44.1 kHz stereo 16-bit PCM")
        frames = wav.getnframes()
        if event < PRE_ROLL + SIDE or event + SIDE > frames:
            raise ValueError("Event outside the usable recording interval")
        # Carry the K filter across chunks. Partial final blocks still enter the PCM digest.
        for start in range(0, frames, RATE):
            count = min(frames - start, RATE)
            raw = wav.readframes(count)
            if len(raw) != count * 4:
                raise ValueError("Truncated WAV data")
            checksum.update(raw)
            x = np.frombuffer(raw, "<i2").reshape(-1, 2).astype(np.float64) / 32768
            weighted, state = signal.sosfilt(FILTERS["K"], x, axis=0, zi=state)
            complete = weighted[:count // BLOCK * BLOCK].reshape(-1, BLOCK, 2)
            powers.extend(np.mean(complete ** 2, axis=1).sum(axis=1))
        wav.setpos(event - PRE_ROLL - SIDE)
        context = np.frombuffer(wav.readframes(PRE_ROLL + SIDE * 2), "<i2").reshape(-1, 2)
    integrated = gated_level(powers)
    return {
        "pcm_sha256": checksum.hexdigest(),
        "frames": frames,
        "marker_frame": event,
        "integrated_lufs": None if integrated is None else round(integrated, 4),
        **around_marker(context),
    }


def compare(x: Path, y: Path, at_x: float, at_y: float):
    left = excerpt(x, at_x)
    right = excerpt(y, at_y)
    return {
        "x": left,
        "y": right,
        "same_pcm": left["pcm_sha256"] == right["pcm_sha256"],
        "y_minus_x": {
            k: round(right[k] - left[k], 4) if None not in (left[k], right[k]) else None
            for k in ("integrated_lufs", "k_before_db", "k_after_db")
        },
    }


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("x", type=Path)
    parser.add_argument("y", type=Path)
    parser.add_argument("--at", type=float, nargs=2, required=True, metavar=("X_SECONDS", "Y_SECONDS"),
                        help="Positions of the same musical event on the two excerpt clocks")
    args = parser.parse_args()
    print(json.dumps(compare(args.x, args.y, *args.at), indent=2, allow_nan=False))
