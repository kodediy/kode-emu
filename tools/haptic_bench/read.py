#!/usr/bin/env python3
"""What run.py kept, in numbers: `python read.py LOG`.

How hard each burst shook the accelerometer at its own frequency, in
thousandths of g (rms, all three axes), and its spread between repeats."""
import cmath
import re
import sys
from collections import defaultdict
from math import pi, sqrt

RATE = 1000


def at(xs, hz):
    """The amplitude of xs at hz, by least squares with its mean out."""
    n, mean = len(xs), sum(xs) / len(xs)
    window = [0.5 - 0.5 * cmath.cos(2 * pi * (i + 0.5) / n).real for i in range(n)]
    s = sum(w * (x - mean) * cmath.exp(-2j * pi * hz * i / RATE) for i, (x, w) in enumerate(zip(xs, window)))
    return 2 * abs(s) / sum(window)


def shake(raw, hz):
    v = [int.from_bytes(raw[i:i + 2], "little", signed=True) for i in range(0, len(raw), 2)]
    keep = [v[i:i + 3] for i in range(0, len(v), 3) if not {-32768, 32767} & set(v[i:i + 3])]
    axes = [[k[a] / 4.096 for k in keep] for a in range(3)]
    # Both clocks may be some per cent off: the strongest near where it should be.
    return max((sqrt(sum(at(x, f) ** 2 for x in axes) / 2), f)
               for f in [hz * (0.94 + 0.005 * i) for i in range(25)])


if __name__ == "__main__":
    text = open(sys.argv[1], errors="replace").read()
    print(*re.findall(r"BENCH (?:driver|supply|failed).*", text), sep="\n")
    bursts = defaultdict(list)
    for what, period, gain, peak, wide, rms, state, bad, n, raw in re.findall(
            r"BENCH burst ([\w.]+) period (\d+) gain (\d+) peak (\d+) wide (\d+) rms ([\d.]+) state (\d+)((?: DRY| UNHEARD)*) n (\d+) ([0-9a-f]*)", text):
        raw = bytes.fromhex(raw)
        if bad or int(state) != 8 or len(raw) < 600:
            print("left out:", what, period, gain, "state", state, bad, n)
            continue
        bursts[what, int(period), int(gain), int(peak), rms].append(shake(raw, 12000 / int(period)))
    for (what, period, gain, peak, rms), got in bursts.items():
        print(f"{what:7} {12000 / period:5.0f} Hz  gain {gain:3}  peak {peak:3}  x{gain * peak / 16256:5.3f}  rms {rms}  "
              f"{' '.join(f'{g:7.1f}' for g, _ in got)} mg  at {got[0][1]:.0f}")
