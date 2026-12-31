#!/usr/bin/env python3
"""The sound bench on a real Kode Dot: `python run.py PORT IMAGE.bin [RECORDER FOLDER]`.

The image goes to its RAM and nothing to its flash. With no recorder it only
gets ready, in silence. With one (rec.swift, compiled) it plays, two minutes,
while the Mac's own microphone records, and leaves both in the folder. Then the
Kode Dot starts again, into kodeOS.

    idf.py -B build/ram -D SDKCONFIG=build/ram.sdk -D SDKCONFIG_DEFAULTS="sdkconfig.defaults;sdkconfig.ram" build
    swiftc -O rec.swift -o build/rec
"""
import subprocess
import sys
import time
from pathlib import Path

import serial

port, image = sys.argv[1:3]
esptool = [sys.executable, "-m", "esptool", "--chip", "esp32p4", "-p", port]
# With no stub: esptool's lives where the program goes.
subprocess.run([*esptool, "--no-stub", "--after", "no-reset", "load-ram", image], check=True)

s = serial.Serial(timeout=1)
s.port, s.dtr, s.rts = port, True, True             # or opening it resets the chip
s.open()
heard = b""


def until(word, seconds):
    global heard
    end = time.monotonic() + seconds
    while word not in heard:
        if time.monotonic() > end:
            return False
        more = s.read(s.in_waiting or 1)
        heard += more
        sys.stdout.buffer.write(more)
        sys.stdout.flush()
    return True


ok = until(b"BENCH ready", 30)
if ok and len(sys.argv) > 4:
    folder = Path(sys.argv[4])
    rec = subprocess.Popen([sys.argv[3], str(folder / "mac.f32")], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
    lines = []
    for line in rec.stdout:
        lines.append(line)
        if line.startswith("REC on"):
            break
    if rec.poll() is None and lines and lines[-1].startswith("REC on"):
        time.sleep(1)
        s.write(b"g")
        ok = until(b"BENCH done", 240)
        time.sleep(1)
        lines += rec.communicate("\n")[0].splitlines(True)
    else:
        ok = False
    print("".join(lines))
    (folder / "dot.txt").write_bytes(heard + b"\n" + "".join(lines).encode())
s.close()
subprocess.run([*esptool, "--after", "hard-reset", "read-mac"], check=True, stdout=subprocess.DEVNULL)
sys.exit(not ok)
