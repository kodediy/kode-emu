#!/usr/bin/env python3
"""What a real Kode Dot takes from its battery doing nothing, on kodeOS and with
the USB cable in: `python idle.py PORT`. Nothing is written in it.

The charger's EN_HIZ takes the board off the cable, whose data goes on, so all
of it comes from the battery and through the gauge. It is put back at the end."""
import re
import sys
import time

import serial

# kode_sys_rest()'s parts: 1 screen, 2 panel, 4 touch, 8 sound, 32 radio
STATES = [("as it is, screen on", None), ("screen off", 7), ("screen, sound and radio off", 47)]

s = serial.Serial(timeout=0.2)
s.port, s.dtr, s.rts = sys.argv[1], True, True         # or opening it resets the chip
s.open()


def ask(line, wait=8):
    s.reset_input_buffer()
    s.write(line.encode() + b"\r\n")
    heard, end = "", time.monotonic() + wait
    while time.monotonic() < end and not re.search(r"^>(ok|err).*\n", heard, re.M):
        heard += s.read(s.in_waiting or 1).decode(errors="replace")
    return [x.strip() for x in heard.splitlines() if x.startswith(">")]


def field(chip, name, value=None):
    said = ask(f'{chip} field="{name}"' + ("" if value is None else f" value={value}"))
    got = re.findall(r"=\s*(-?\d+)", " ".join(said))
    if not got:
        raise SystemExit(f"{chip} {name}: {said}")
    return int(got[-1])


for what in ("info", "bat_info", "wifi_info"):
    print(what, *ask(what), sep="\n  ")
try:
    if field("pmic", "en_hiz", 1) != 1:
        raise SystemExit("EN_HIZ does not hold")
    for name, parts in STATES:
        if parts:
            said = ask(f"rest parts={parts}")
            print(said)
            if ">ok" not in said:
                continue
        time.sleep(25)
        got = []
        for _ in range(40):
            got.append(field("gauge", "current_ma"))
            time.sleep(1)
        mean, mv = sum(got) / len(got), field("gauge", "vcell_mv")
        print(f"{name}: {mean:.1f} mA (from {min(got)} to {max(got)}), {mv} mV", flush=True)
        if parts:
            print(ask("rest_end"))
finally:
    print("EN_HIZ back at", field("pmic", "en_hiz", 0))
    ask("restart", 2)
