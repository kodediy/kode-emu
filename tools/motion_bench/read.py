#!/usr/bin/env python3
"""What the bench said, in numbers: `python read.py LOG`."""
import re
import sys

import numpy as np

ACCEL = [16384, 8192, 4096, 2048]  # counts a g, by CTRL2's range
GYRO = [2048, 1024, 512, 256, 128, 64, 32, 16]  # counts a dps, by CTRL3's
FIELD = {0x0: 1000, 0x4: 2500, 0x8: 3750, 0xC: 15000}  # counts a gauss, by CTRL2's


def words(raw, n):
    return np.frombuffer(bytes.fromhex(raw), "<i2").reshape(-1, n).astype(float)


def row(v, digits=2):
    return " ".join(f"{x:8.{digits}f}" for x in v)


def noise(v):
    """The rms about the mean, and by the steps between neighbours, which no slow drift is in."""
    return f"mean {row(v.mean(0))}  rms {row(v.std(0, ddof=1))}  by steps {row(np.diff(v, axis=0).std(0) / 2 ** .5)}"


def sphere(m):
    """The centre and radius of the sphere nearest to the readings, and how far off it they are."""
    a = np.c_[2 * m, np.ones(len(m))]
    s = np.linalg.lstsq(a, (m ** 2).sum(1), rcond=None)[0]
    c, r = s[:3], (s[3] + s[:3] @ s[:3]) ** 0.5
    return c, r, np.linalg.norm(m - c, axis=1) - r


def ellipsoid(m):
    """The centre and the half axes, and which way they look: iron that bends the field."""
    o = m.mean(0)
    x, y, z = ((m - o) / 1000).T
    a = np.c_[x * x, y * y, z * z, 2 * x * y, 2 * x * z, 2 * y * z, 2 * x, 2 * y, 2 * z]
    p = np.linalg.lstsq(a, np.ones(len(m)), rcond=None)[0]
    q = np.array([[p[0], p[3], p[4]], [p[3], p[1], p[5]], [p[4], p[5], p[2]]])
    c = -np.linalg.solve(q, p[6:])
    w, v = np.linalg.eigh(q / (1 + c @ q @ c))
    return c * 1000 + o, 1000 / np.sqrt(w), v


def main():
    text = open(sys.argv[1], errors="replace").read()
    print(*re.findall(r"BENCH (?:accelerometer|temperature|failed|\w+ skipped).*", text), sep="\n")
    sets = {}
    for what, c2, c3, c5, us, raw in re.findall(
            r"BENCH imu (\w+) ctrl2 (\w+) ctrl3 (\w+) ctrl5 (\w+) us (\d+) n \d+ ([0-9a-f]+)", text):
        sets.setdefault((what, int(c2, 16), int(c3, 16), int(c5, 16)), []).append((int(us), words(raw, 6)))
    for (what, c2, c3, c5), got in sets.items():
        v = np.concatenate([w for _, w in got])
        hz = np.mean([len(w) * 1e6 / us for us, w in got if us])
        print(f"\nimu {what}: {hz:.1f} Hz, filter {c5:02x}")
        a, g = v[:, :3] * 1000 / ACCEL[c2 >> 4 & 3], v[:, 3:] / GYRO[c3 >> 4 & 7]
        if what == "motor":
            # Each FIFO apart: they are not one stretch.
            for name, k in ("mg ", 1000 / ACCEL[c2 >> 4 & 3]), ("dps", 1 / GYRO[c3 >> 4 & 7]):
                at = slice(0, 3) if name == "mg " else slice(3, 6)
                print(f"  {name} rms {row(np.sqrt(np.mean([w[:, at].std(0) ** 2 for _, w in got], 0)) * k)}")
            continue
        print(f"  mg   {noise(a)}\n  dps  {noise(g)}")
    for what, c1, c2, us, raw in re.findall(
            r"BENCH mag ([\w.]+) ctrl1 (\w+) ctrl2 (\w+) us (\d+) n \d+ ([0-9a-f]+)", text):
        m = words(raw, 3) * 1000 / FIELD[int(c2, 16) & 0xC]
        print(f"\nmag {what} (ctrl1 {c1} ctrl2 {c2}): {len(m) * 1e6 / int(us):.1f} Hz\n  mG   {noise(m)}")
    turns = {}
    for what, ms, raw in re.findall(r"BENCH turn (\w+) (\d+) ([0-9a-f]{36})", text):
        turns.setdefault(what, []).append(words(raw, 9)[0])
    for what, v in turns.items():
        v = np.array(v)
        m, a, g = v[:, :3] / 3.75, v[:, 3:6] / 4.096, v[:, 6:] / 32
        c, r, off = sphere(m)
        sure = np.abs(off) < 3 * off.std()
        c, r, off = sphere(m[sure])
        print(f"\nturned, {what}: {len(m)} readings, {len(m) - sure.sum()} left out"
              f"\n  mG   from {row(m.min(0), 0)} to {row(m.max(0), 0)}"
              f"\n  sphere: centre {row(c, 1)}  radius {r:.1f}  off it {off.std():.1f} rms")
        c, axes, way = ellipsoid(m[sure])
        print(f"  ellipsoid: centre {row(c, 1)}  half axes {row(axes, 1)}")
        for n, w in zip(axes, way.T):
            print(f"    {n:.1f} along {row(w)}")
        slow = np.linalg.norm(g - np.median(g, 0), axis=1) < 40
        if slow.sum() > 100:
            c, r, off = sphere(a[slow])
            print(f"  accelerometer, when slow: centre {row(c, 1)} mg  radius {r:.1f}  off it {off.std():.1f} rms")


if __name__ == "__main__":
    main()
