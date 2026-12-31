#!/usr/bin/env python3
"""What the buttons bench heard: `python read.py bench.log`.

Per button and round: the presses, how many of their closings and openings
bounce, for how long (most, us), the longest quiet inside a bounce (which a
filter must outlast) and the shortest press."""
import re
import sys
from collections import defaultdict

APART_US = 15000        # quiet for so long, and what comes next is not the same bounce

ends = defaultdict(lambda: ([], []))
press = defaultdict(list)
for line in open(sys.argv[1], errors="replace"):
    m = re.search(r"BENCH (soft|hard|quick|held) (\w+) int (\d+) edges (\d+):(.*)", line)
    if not m:
        continue
    key, gaps = (m[2], m[1]), [int(g) for g in m[5].split()]
    run, down, since, at = [], True, 0, 0
    for i, g in enumerate(gaps + [10**9]):
        at += g
        if g < APART_US:
            run.append(g)
            continue
        # The contact rests now, closed or open, by how many changes there were.
        closed = i % 2 == 0
        ends[key][0 if closed else 1].append(run)
        if closed:
            since = at - g - sum(run)
        else:
            press[key].append(at - g - sum(run) - since)
        run = []

print(f"{'button':8}{'round':7}{'':9}{'n':>4}{'bounce':>8}{'longest':>9}{'quiet':>7}{'changes':>9}{'shortest press':>16}")
for (b, r), both in sorted(ends.items()):
    for what, runs in zip(("closes", "opens"), both):
        rung = [x for x in runs if x]
        print(f"{b:8}{r:7}{what:9}{len(runs):4}{len(rung):8}{max(map(sum, rung), default=0):9}"
              f"{max((max(x) for x in rung), default=0):7}{max(map(len, rung), default=0):9}"
              + (f"{min(press[b, r], default=0):16}" if what == "opens" else ""))
