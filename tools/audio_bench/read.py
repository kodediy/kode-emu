#!/usr/bin/env python3
"""What a computer's microphone heard of the sound bench: `python read.py FOLDER`.

With run.py's dot.txt and mac.f32 it prints, for each tone, the level at the
Kode Dot's microphone and at the Mac's (dB of full scale), then the Mac's
second and third harmonic and, under 44.1 kHz, the image about the sample rate."""
import cmath
import math
import sys
from array import array
from pathlib import Path

folder = Path(sys.argv[1])
fs, less = 48000, 6
heard = array("f")
heard.frombytes((folder / "mac.f32").read_bytes())
few = [sum(heard[i:i + less]) / less for i in range(0, len(heard) - less, less)]
rate = fs / less
chirp = [math.sin(2 * math.pi * (500 * t + 2500 / 0.6 * t * t)) for t in (i / rate for i in range(int(0.3 * rate)))]


def find(first, last):
    """Where the chirp that opens a segment is, in seconds, and how sure that is."""
    a, best = max(0, int(first * rate)), (0.0, first)
    for lag in range(a, min(int(last * rate), len(few) - len(chirp))):
        v = abs(sum(map(lambda x, y: x * y, few[lag:lag + len(chirp)], chirp)))
        best = max(best, (v, lag / rate))
    power = math.sqrt(sum(x * x for x in few[int(best[1] * rate):int(best[1] * rate) + len(chirp)]) * len(chirp) / 2) or 1
    return best[1], best[0] / power


def level(at, f):
    """dB of the tone at @f in the 0.16 s from @at, through a Hann window."""
    if f <= 0 or f >= fs / 2:
        return -199.0
    a, n = int(at * fs), int(0.16 * fs)
    turn, c, w, h = 0j, cmath.exp(-2j * math.pi * f / fs), 1 + 0j, 2 * math.pi / n
    for i, x in enumerate(heard[a:a + n]):
        turn += x * (0.5 - 0.5 * math.cos(h * i)) * w
        w *= c
    return 20 * math.log10(4 * abs(turn) / n + 1e-12)


segments, amp, after = [], None, None
for line in (folder / "dot.txt").read_text(errors="replace").splitlines():
    p = line.split()
    if line.startswith("S ") and len(p) == 8:
        segments.append((p[1], int(p[3]), float(p[5]), []))
    elif line.startswith("T ") and segments:
        segments[-1][3].append([float(x) for x in p[1:]])
    elif line.startswith("A ms"):
        amp = int(p[2]) / 1000
        after = len(segments)

end = 0.0
for i, (name, r, a, tones) in enumerate(segments):
    if i == after:
        end += amp + 0.2
    at, sure = find(end - 0.2, end + (3 if i == 0 else 1.2))
    if sure < 0.2:
        at = end + 0.05
    print(f"\nS {name} rate {r} amp {a} at {at:.3f} s, sure {sure:.2f}")
    for k, (f, own, every, peak, *_) in enumerate(tones):
        t = at + 0.5 + 0.3 * k + 0.08
        n = heard[int(t * fs):int((t + 0.16) * fs)]
        whole = 10 * math.log10(2 * sum(x * x for x in n) / max(1, len(n)) + 1e-14)
        if f == 0:
            print(f"  room {k}: dot {every:.1f}, mac {whole:.1f} | mac at " +
                  " ".join(f"{g}:{level(t, g):.0f}" for g in (100, 200, 400, 800, 1600, 3200, 6400, 12800)))
            continue
        image = f" image {level(t, r - f):.1f}" if r < 44100 else ""
        print(f"  {f:.1f} dot {own:.2f} ({every:.2f}, peak {peak:.1f}) mac {level(t, f):.2f} ({whole:.2f}) "
              f"h2 {level(t, 2 * f):.1f} h3 {level(t, 3 * f):.1f}{image}")
    end = at + 0.5 + 0.3 * len(tones)
