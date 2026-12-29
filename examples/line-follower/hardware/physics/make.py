#!/usr/bin/env python3
"""track.xml: the line the robot follows, and its two stops.

    python make.py

The robot itself comes from ../design/line-follower.sc: Kode Emu makes design.xml.
"""
import math
from pathlib import Path

HERE = Path(__file__).resolve().parent

R, X = 190, 200          # the ends' radius and where they start: tighter, and the motors at 0.4 A hardly turn it with the pot up
NEAR = 110               # from a stop's first mark to the second
WIDE, HIGH = 15, 0.3     # insulating tape, a little thick so that it is seen


def bump(x):
    return -R + 20 * (1 - math.cos(2 * math.pi * (x + 50) / (X + 50))) / 2


def track() -> str:
    """The line, once round to the left: a straight, a bump, a half turn, a straight and a half turn."""
    line = [(-X, -R), (-50, -R)]
    line += [(x, bump(x)) for x in (-50 + (X + 50) * i / 32 for i in range(1, 33))]
    line += [(X + R * math.sin(a), -R * math.cos(a)) for a in (math.pi * i / 40 for i in range(1, 41))]
    line += [(-X - R * math.sin(a), R * math.cos(a)) for a in (math.pi * i / 40 for i in range(0, 41))]
    out, half = [], HIGH / 2000
    put = lambda x, y, l, w, a: out.append(f'<geom class="tape" pos="{x / 1000:.5f} {y / 1000:.5f} {half:.5f}" size="{l / 2000:.5f} {w / 2000:.5f} {half:.5f}" euler="0 0 {a:.5f}"/>')
    for (x0, y0), (x1, y1) in zip(line, line[1:]):
        long = math.hypot(x1 - x0, y1 - y0)
        # As much longer as closes the corner on its outside.
        put((x0 + x1) / 2, (y0 + y1) / 2, long + 1.6, WIDE, math.atan2(y1 - y0, x1 - x0))
    # The stops, two marks each across the line: where it picks up, and where it puts down.
    for x, y, ahead in ((-20, R, -1), (-80, -R, 1)):
        put(x - ahead * NEAR, y, WIDE, 70, 0)
        put(x, y, WIDE, 70, 0)
    return f"""<!-- Made by make.py: a white sheet and black tape {WIDE} mm wide. -->
<mujoco>
  <compiler angle="radian"/>
  <default><default class="tape"><geom type="box" contype="0" conaffinity="0" group="1" rgba=".035 .035 .04 1"/></default></default>
  <worldbody>
    <geom name="sheet" type="box" contype="0" conaffinity="0" group="1" rgba=".95 .95 .94 1" pos="0 0 .00005" size="{(X + R + 32) / 1000} {(R + 45) / 1000} .00005"/>
    {(chr(10) + "    ").join(out)}
  </worldbody>
</mujoco>
"""


if __name__ == "__main__":
    (HERE / "track.xml").write_text(track())
