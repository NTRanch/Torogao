#!/usr/bin/env python3
"""Compare upper-face channel motion between two bridge weights files.

Usage: measure_upper_face.py <zero-emotion weights.json> <a2e weights.json>

Prints, for every channel whose name marks it as upper-face (eyeLook,
eyeBlink, brow), the peak and the range (max-min) in each file, plus
the frame counts. Gate 1's zero-emotion baseline: eyeLook exactly
constant, eyeBlink peak 0.03, browInnerUp <= 0.04. This script is the
measurement half of the A2E comparison; the eye verdict stays the
Owner's.
"""
import json
import sys

UPPER_PREFIXES = ("eyeLook", "eyeBlink", "brow")


def load(path):
    with open(path) as f:
        doc = json.load(f)
    names = doc["blendshapeNames"]
    weights = doc["weights"]
    return names, weights


def stats(names, weights, idx):
    col = [row[idx] for row in weights]
    return max(col), max(col) - min(col)


def main():
    if len(sys.argv) != 3:
        print(__doc__)
        return 2
    names_a, weights_a = load(sys.argv[1])
    names_b, weights_b = load(sys.argv[2])
    if names_a != names_b:
        print("channel name sets differ between the two files")
        return 1
    print(f"frames: zero-emotion {len(weights_a)}, a2e {len(weights_b)}")
    print(f"{'channel':28s} {'peak0':>8s} {'range0':>8s} {'peakA2E':>8s} {'rangeA2E':>8s}")
    for i, name in enumerate(names_a):
        if not name.startswith(UPPER_PREFIXES):
            continue
        peak_a, range_a = stats(names_a, weights_a, i)
        peak_b, range_b = stats(names_b, weights_b, i)
        print(f"{name:28s} {peak_a:8.4f} {range_a:8.4f} {peak_b:8.4f} {range_b:8.4f}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
