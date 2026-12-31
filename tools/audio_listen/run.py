#!/usr/bin/env python3
"""The listening test on a real Kode Dot: `python run.py PORT IMAGE.bin [MINUTES [measure]]`.

The image goes to its RAM and the sounds to its PSRAM: nothing to its flash. It
stays for the minutes (30), or until Ctrl+C, and the Kode Dot starts again, into
kodeOS. With `measure` it first plays each one for 5 s at the most volume, and its
own microphone tells how loud it hears it, by thirds of an octave."""
import lzma
import re
import subprocess
import sys
import time
from array import array
from pathlib import Path

import serial

port, image = sys.argv[1:3]
minutes = float(sys.argv[3]) if len(sys.argv) > 3 else 30


def sounds():
    """What sounds.py packed: second differences, the low bytes and then the high."""
    d = lzma.decompress(Path(__file__).with_name("sounds.xz").read_bytes())
    n = len(d) // 2
    out, step, v = array("H"), 0, 0
    for i in range(n):
        step = (step + d[i] + (d[n + i] << 8)) & 0xFFFF
        v = (v + step) & 0xFFFF
        out.append(v)
    return out.tobytes()


pcm = sounds()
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
    while not (found := re.search(word, heard)):
        if time.monotonic() > end or re.search(rb"\nE [^(]", heard):  # not what ESP-IDF logs
            print(heard.decode(errors="replace"))
            sys.exit(f"it did not say {word.decode()}")
        heard += s.read(s.in_waiting or 1)
    heard = heard[found.end():]
    return found


try:
    wants = int(until(rb"LISTEN wants (\d+)\s", 30)[1])
    if wants != len(pcm):
        sys.exit(f"it wants {wants} bytes and there are {len(pcm)}: the image is of other sounds")
    total = 0
    for i in range(0, len(pcm), 4096):
        s.write(pcm[i:i + 4096])
        until(rb"\+", 10)
    for b in pcm:
        total = (total * 31 + b) & 0xFFFFFFFF
    if int(until(rb"LISTEN sum ([0-9a-f]{8})", 10)[1], 16) != total:
        sys.exit("the sounds did not get there whole")
    until(rb"LISTEN way", 30)
    if len(sys.argv) > 4:
        s.write(b"m")
        line = b""
        while not line.startswith(b"M 2 2 "):
            line = until(rb"M [0-9. -]+\r?\n", 20)[0]
            print(line.decode(), end="", flush=True)
    print("It plays. Its top button changes the equalizer.", flush=True)
    end = time.monotonic() + minutes * 60
    while time.monotonic() < end:
        sys.stdout.buffer.write(s.read(s.in_waiting or 1))
        sys.stdout.flush()
except KeyboardInterrupt:
    pass
finally:
    s.close()
    subprocess.run([*esptool, "--after", "hard-reset", "read-mac"], check=True, stdout=subprocess.DEVNULL)
