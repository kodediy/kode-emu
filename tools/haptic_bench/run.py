#!/usr/bin/env python3
"""The vibration bench on a real Kode Dot: `python run.py PORT IMAGE.bin [SECONDS]`.

The image goes to its RAM and nothing to its flash. What it says is printed
until it is done, and then the Kode Dot starts again, into kodeOS."""
import subprocess
import sys
import time

import serial

port, image = sys.argv[1:3]
seconds = int(sys.argv[3]) if len(sys.argv) > 3 else 300
esptool = [sys.executable, "-m", "esptool", "--chip", "esp32p4", "-p", port]
# With no stub: esptool's lives where the program goes.
subprocess.run([*esptool, "--no-stub", "--after", "no-reset", "load-ram", image], check=True)

s = serial.Serial(timeout=1)
s.port, s.dtr, s.rts = port, True, True             # or opening it resets the chip
s.open()
heard, end = b"", time.monotonic() + seconds
while b"BENCH done" not in heard and time.monotonic() < end:
    more = s.read(s.in_waiting or 1)
    heard += more
    sys.stdout.buffer.write(more)
    sys.stdout.flush()
s.close()
subprocess.run([*esptool, "--after", "hard-reset", "read-mac"], check=True, stdout=subprocess.DEVNULL)
sys.exit(b"BENCH done" not in heard)
