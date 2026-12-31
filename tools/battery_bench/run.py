#!/usr/bin/env python3
"""The battery's discharge curve on a real Kode Dot.

  python run.py PORT IMAGE.bin OUT.csv   starts it: into its RAM, nothing in its flash
  python run.py PORT - OUT.csv           takes up again one that is running
  python run.py OUT.csv                  the curve of one already measured

It takes a night. The readings are in the Kode Dot too, so a computer that
sleeps loses none. At the end the Kode Dot starts again, into kodeOS."""
import subprocess
import sys
import time

FIELDS = 8


def readings(path):
    rows = {}
    for line in open(path):
        r = line.strip().split(",")
        if len(r) == FIELDS and r[0].isdigit():
            rows[int(r[0])] = r
    return [rows[n] for n in sorted(rows)]


def curve(path):
    """What `kbsp_cell.h` wants: the resting voltage at each percentage, and the resistance."""
    rests, ohms, before = [], [], None
    for r in readings(path):
        phase, mv, ma, out = r[2], float(r[3]), float(r[4]), float(r[5])
        if phase == "D":
            if rests and rests[-1][2]:
                rests[-1][2] = False                     # that rest is over
            before = (mv, ma)
        elif phase == "R" and abs(ma) < 8:
            if not rests or not rests[-1][2]:
                rests.append([mv, out, True])
                if before:
                    ohms.append((mv - before[0]) / before[1] * 1000)
            rests[-1][:2] = mv, out
    if len(rests) < 3:
        print("not enough rests for a curve")
        return
    total = rests[-1][1]
    print(f"{total:.0f} mAh from full to flat, {len(rests)} rests")
    if ohms:
        ohms.sort()
        print(f"resistance, seconds after the load goes: {ohms[len(ohms) // 2]:.0f} mOhm")
    points = [(100 * (1 - out / total), mv) for mv, out, _ in rests][::-1]
    for want in (0, 2, 5, 10, 15, 20, 30, 40, 50, 60, 70, 80, 90, 95, 100):
        for (p0, v0), (p1, v1) in zip(points, points[1:]):
            if p0 <= want <= p1 and p1 > p0:
                print(f"{want:4} %  {v0 + (v1 - v0) * (want - p0) / (p1 - p0):6.0f} mV")
                break


def measure(port, image, out):
    import serial
    esptool = [sys.executable, "-m", "esptool", "--chip", "esp32p4", "-p", port]
    if image != "-":
        # With no stub: esptool's lives where the program goes.
        subprocess.run([*esptool, "--no-stub", "--after", "no-reset", "load-ram", image], check=True)
    s, text, seen, asked = None, b"", set(), 0
    if image == "-":
        seen = {int(r[0]) for r in readings(out)}
    with open(out, "a") as f:
        while True:
            try:
                if s is None:
                    s = serial.Serial(timeout=1)
                    s.port, s.dtr, s.rts = port, True, True    # or opening it resets the chip
                    s.open()
                text += s.read(s.in_waiting or 1)
            except (OSError, serial.SerialException):
                s, text = None, b""
                time.sleep(5)
                continue
            *lines, text = text.split(b"\n")
            for line in lines:
                line = line.decode(errors="replace").strip()
                if line.startswith("B,") and line.count(",") == FIELDS:
                    n = int(line.split(",")[1])
                    if n not in seen:
                        seen.add(n)
                        f.write(line[2:] + "\n")
                        f.flush()
                elif line.startswith("#"):
                    print(line, flush=True)
                missing = seen and len(seen) <= max(seen)
                if missing and time.monotonic() - asked > 60:
                    asked = time.monotonic()
                    s.write(b"d\n")
                if line == "BENCH done" and not missing:
                    s.close()
                    subprocess.run([*esptool, "--after", "hard-reset", "read-mac"], check=True,
                                   stdout=subprocess.DEVNULL)
                    return


if len(sys.argv) == 4:
    measure(*sys.argv[1:])
elif len(sys.argv) != 2:
    sys.exit(__doc__)
curve(sys.argv[-1])
