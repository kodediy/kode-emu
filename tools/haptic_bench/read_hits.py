#!/usr/bin/env python3
"""The single hits run.py kept, in numbers: `python read_hits.py LOG`.

For each kind, the mean of its repeats: the peak in thousandths of g, how many
ms it stays over a quarter and a tenth of it, what is left 30 ms after the last
push, and the envelope every 4 ms from the first sample on. With `--whole`, each
vibration in one line instead: its pieces joined, every 2 ms from its first
sample, and how much its repeats differ at the peak."""
import cmath
import re
import sys
from collections import defaultdict
from math import pi, sqrt

HZ, HALF = 240, 4  # listened to at HZ, through a Hann window of 2 x HALF ms


def envelope(raw):
    v = [int.from_bytes(raw[i:i + 2], "little", signed=True) / 4.096 for i in range(0, len(raw), 2)]
    out = [0.0] * (len(v) // 3)
    window = [(d, 0.5 + 0.5 * cmath.cos(pi * d / HALF).real) for d in range(-HALF + 1, HALF)]
    for a in range(3):
        x = v[a::3]
        mean = sum(x) / len(x)
        for i in range(len(x)):
            near = [(d, w) for d, w in window if 0 <= i + d < len(x)]
            s = sum(w * (x[i + d] - mean) * cmath.exp(-2j * pi * HZ * (i + d) / 1000) for d, w in near)
            out[i] += (2 * abs(s) / sum(w for _, w in near)) ** 2
    return [sqrt(e) for e in out]


def over(env, part):
    top = max(env)
    those = [i for i, e in enumerate(env) if e > top * part]
    return those[-1] - those[0] + 1, those[-1] >= len(env) - 3


if __name__ == "__main__":
    text = open(sys.argv[1], errors="replace").read()
    print(*re.findall(r"BENCH (?:driver|supply|failed).*", text), sep="\n")
    kinds = defaultdict(list)
    for key, ear, states, b1, n, raw in re.findall(r"BENCH hit (.*?) ear (-?\d+) states (\d+) busy (\d+) n (\d+) ([0-9a-f]+)", text):
        hz, on, stop = map(float, re.search(r"hz ([\d.]+) on ([\d.]+) stop ([\d.]+)", key).groups())
        if int(n) == 128 and len(raw) == 1536:
            kinds[key].append((envelope(bytes.fromhex(raw)), (on + stop) * 500 / hz, int(ear) / 1000, int(b1) / 1000, int(states)))
        else:
            print("left out:", key, n)
    if "--whole" in sys.argv:
        whole, apart = defaultdict(dict), {}
        for key, got in kinds.items():
            name, ear = key.split()[0], got[0][2]
            apart.setdefault(name, []).append((max(max(g[0]) for g in got) - min(max(g[0]) for g in got)) / 2)
            for i in range(3, 125):  # its ends lack half the window
                whole[name].setdefault(round(ear + i), sum(g[0][i] for g in got) / len(got))
        for name, at in whole.items():
            print(f"{name} | +-{max(apart[name]):.0f} | {' '.join(f'{at[t]:.0f}' for t in range(0, max(at) + 1, 2) if t in at)}")
        sys.exit()
    for key, got in kinds.items():
        env = [sum(g[0][i] for g in got) / len(got) for i in range(128)]
        ear, end = got[0][2], got[0][1]
        (q, qe), (t, te) = over(env, 0.25), over(env, 0.1)
        later = round(end - ear + 30)
        left = f"{env[later]:5.1f}" if 0 <= later < 128 else "    -"
        spread = max(max(g[0]) for g in got) - min(max(g[0]) for g in got)
        first = max(0, round(-ear))
        print(f"{key} | n {len(got)} peak {max(env):6.1f} +-{spread / 2:4.1f} mg  25% {q}{'+' * qe} ms  10% {t}{'+' * te} ms  "
              f"left {left}  busy to {got[0][3]:.0f} ms, states {got[0][4]:#x} | {' '.join(f'{e:.0f}' for e in env[first:first + 80:4])}")
