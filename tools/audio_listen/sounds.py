#!/usr/bin/env python3
"""Makes what the listening test plays: `python sounds.py VOICE FOLDER`.

VOICE is a voice of Piper as sherpa-onnx has it (vits-piper-es_ES-davefx-medium:
made from recordings given away under CC0). The music and the interface's sounds
are made here. It fits both equalizers to the speaker in its case, as measured
(crates/kodedot-board/src/audio.rs), and the gains that make each piece as loud
the three ways, and writes sounds.pcm (16 bits, 48 kHz, one channel, the pieces
one after another), the same in sounds.xz for run.py, main/sounds.h and what each would sound like at the speaker,
as WAV files. Needs numpy, scipy and sherpa-onnx 1.12.40."""
import lzma
import sys
import wave
from pathlib import Path

import numpy as np
from scipy.optimize import differential_evolution
from scipy.signal import lfilter, resample_poly, sosfilt, sosfreqz

FS = 48000
rng = np.random.default_rng(4)


# ---- the pieces

def voice(folder):
    import sherpa_onnx as so
    f = Path(folder)
    vits = so.OfflineTtsVitsModelConfig(model=str(next(f.glob("*.onnx"))), tokens=str(f / "tokens.txt"),
                                        data_dir=str(f / "espeak-ng-data"))
    tts = so.OfflineTts(so.OfflineTtsConfig(model=so.OfflineTtsModelConfig(vits=vits)))
    a = tts.generate("Hola, soy tu Kode Dot. Hoy hace sol, y a las siete tienes clase de guitarra. "
                     "¿Quieres que te avise un rato antes?", speed=1.0)
    x = resample_poly(np.array(a.samples), FS, a.sample_rate)
    return np.concatenate([x, np.zeros(int(0.6 * FS))])


def note(m):
    return 440 * 2 ** ((m - 69) / 12)


def ring(hz, seconds, fall, bright, tone=1.0):
    """A struck string or bell: a sine that another, dying sooner, bends."""
    t = np.arange(int(seconds * FS)) / FS
    x = np.sin(2 * np.pi * hz * t + bright * np.exp(-t / (fall / 3)) * np.sin(2 * np.pi * hz * tone * t))
    return x * np.exp(-t / fall) * np.minimum(1, t / 0.003) * np.minimum(1, (t[-1] - t) / 0.01)


def add(out, at, x, by):
    a = int(at * FS)
    n = min(len(x), len(out) - a)
    out[a:a + n] += by * x[:n]


def music():
    beat = 60 / 100
    out = np.zeros(int(16 * beat * FS))
    chords = [(57, 60, 64, 67), (53, 57, 60, 64), (48, 55, 60, 64), (55, 59, 62, 65)]
    tune = [(0, 76), (.5, 79), (1.5, 81), (2.5, 79), (3, 76), (4, 77), (4.5, 76), (5.5, 72), (6.5, 74), (7, 76),
            (8, 79), (8.5, 84), (9.5, 83), (10.5, 79), (11, 76), (12, 74), (12.5, 77), (13.5, 79), (14, 83), (15, 79)]
    for b, c in enumerate(chords):
        for at in (0, 1.5, 2.5):
            for m in c:
                add(out, (4 * b + at) * beat, ring(note(m), 1.2, 0.5, 1.2), 0.11)
        for at in (0, 0.75, 2, 2.75):
            add(out, (4 * b + at) * beat, ring(note(c[0] - 12), 0.6, 0.3, 2.0), 0.35)
    for at, m in tune:
        add(out, at * beat, ring(note(m), 0.9, 0.35, 1.6, 2.0), 0.24)
    for i in range(32):
        n = rng.standard_normal(int(0.05 * FS))
        n = np.diff(n, prepend=0) * np.exp(-np.arange(len(n)) / (0.012 * FS))
        add(out, i * beat / 2, n, 0.05 if i % 2 else 0.03)
    for b in range(16):
        t = np.arange(int(0.18 * FS)) / FS
        if b % 2:
            add(out, b * beat, rng.standard_normal(len(t)) * np.exp(-t / 0.035), 0.12)
        else:
            add(out, b * beat, np.sin(2 * np.pi * (50 * t + 4 * (1 - np.exp(-t / 0.03)))) * np.exp(-t / 0.07), 0.6)
    return out


def interface():
    out = np.zeros(int(9 * FS))
    at = 0.1
    for notes in ([(0, 96, .02)], [(0, 96, .02)], [(0, 88, .05), (.07, 93, .08)], [(0, 93, .05), (.07, 88, .08)],
                  [(0, 84, .1), (.09, 88, .1), (.18, 91, .25)], [(0, 76, .08), (.13, 71, .15)], [(0, 91, .3), (.16, 96, .4)]):
        for t, m, fall in notes:
            add(out, at + t, ring(note(m), 5 * fall, fall, 0.8, 2.0), 0.5)
        at += notes[-1][0] + 4 * notes[-1][2] + 0.35
    return out[:int(at * FS)]


# ---- the speaker, as crates/kodedot-board/src/audio.rs has it

def shape(kind, hz, q, db=0.0):
    w = 2 * np.pi * hz / FS
    s, c = np.sin(w), np.cos(w)
    al, g = s / (2 * q), 10 ** (db / 40)
    if kind == "high":
        b, a = [(1 + c) / 2, -(1 + c), (1 + c) / 2], [1 + al, -2 * c, 1 - al]
    elif kind == "peak":
        b, a = [1 + al * g, -2 * c, 1 - al * g], [1 + al / g, -2 * c, 1 - al / g]
    else:
        r = 2 * np.sqrt(g) * al
        b = [g * ((g + 1) + (g - 1) * c + r), -2 * g * ((g - 1) + (g + 1) * c), g * ((g + 1) + (g - 1) * c - r)]
        a = [(g + 1) - (g - 1) * c + r, 2 * ((g - 1) - (g + 1) * c), (g + 1) - (g - 1) * c - r]
    return np.concatenate([b, a]) / a[0]


SPEAKER = np.array([shape("high", 1308, 2.494), shape("peak", 150, .481, -4.18), shape("above", 6088, .8, 9.94),
                    shape("peak", 9700, 8, -6.76), shape("above", 13407, 1, -25)])
k = np.tan(np.pi * 390 / FS)
BOARD = np.array([[1 / (1 + k), -1 / (1 + k), 0, 1, -(1 - k) / (1 + k), 0]])
HEARD = np.vstack([SPEAKER, BOARD])
# The ear's: ITU-R BS.1770 at 48 kHz.
EAR = np.array([[1.53512485958697, -2.69169618940638, 1.19839281085285, 1, -1.69065929318241, 0.73248077421585],
                [1, -2, 1, 1, -1.99004745483398, 0.99007225036621]])

# What the software one is raised by, to be as loud as the sound was, where a
# limiter keeps the peaks: 4 dB.
LIFT = 1.585

F = np.geomspace(100, 16000, 300)


def db(sos):
    return 20 * np.log10(np.abs(sosfreqz(np.atleast_2d(sos), F, fs=FS)[1]) + 1e-9)


RAW = db(HEARD)
# Level from 700 Hz to 10 kHz; under that and over that it counts less and less.
WEIGHT = np.where(F < 700, (F / 700) ** 4, np.where(F > 10000, (10000 / F) ** 4, 1.0))


def uneven(sos):
    y = RAW + db(sos)
    y = y - np.sum(WEIGHT * y) / WEIGHT.sum()
    return np.sqrt(np.sum(WEIGHT * y ** 2) / WEIGHT.sum())


def cost(sos):
    """Even, and with no frequency over 9 dB above the middle: whatever goes up there
    is taken from how loud all of it can be."""
    y = db(sos)
    return uneven(sos) + 0.5 * max(0, y.max() - np.median(y[(F > 1000) & (F < 5000)]) - 9)


def coefficient(v):
    """In the chip's words: six signed powers of two."""
    beams = [(abs(v), v, ())]
    for _ in range(6):
        more = [(abs(r - s * 2.0 ** -n), r - s * 2.0 ** -n, t + ((s, n),)) for _, r, t in beams for s in (1, -1) for n in range(16)]
        beams = sorted(more, key=lambda x: x[0])[:200]
    word = 0
    for s, n in beams[0][2]:
        word = word << 5 | (s < 0) << 4 | n
    return word


def chip():
    """The DAC's equalizer is of the first order. No frequency goes up in it, or it would cut the peaks off."""
    def of(p):
        zero, pole = p
        b = np.array([1, -zero, 0, 1, -pole, 0.0])
        b[:3] /= max(abs((1 - zero) / (1 - pole)), abs((1 + zero) / (1 + pole)))
        return b
    r = differential_evolution(lambda p: cost(of(p)), [(-.99, .999)] * 2, seed=1, tol=1e-8)
    s = of(r.x)
    return s, [coefficient(v) for v in (s[0], s[1], -s[4])]


def software():
    """What a speaker this small cannot give is taken out, and five bands even the rest."""
    def of(p):
        out = [shape("high", 280, .8)]
        for i in range(4):
            out.append(shape("peak", 10 ** p[3 * i], p[3 * i + 1], p[3 * i + 2]))
        out.append(shape("above", 10 ** p[12], .7, p[13]))
        return np.array(out)

    lim = [(np.log10(350), np.log10(800)), (.4, 3), (-3, 12), (np.log10(900), np.log10(2000)), (.5, 4), (-12, 3),
           (np.log10(1500), np.log10(5000)), (.5, 4), (-9, 9), (np.log10(5000), np.log10(10500)), (.7, 6), (-9, 9),
           (np.log10(4000), np.log10(9000)), (-9, 6)]
    r = differential_evolution(lambda p: cost(of(p)), lim, seed=1, maxiter=700, popsize=12, tol=1e-6)
    print("software:", [round(float(10 ** v if i in (0, 3, 6, 9, 12) else v), 2) for i, v in enumerate(r.x)])
    return of(r.x)


def loudness(x):
    """LUFS, of what is not silence (BS.1770's gates)."""
    y = sosfilt(EAR, x) ** 2
    n, hop = int(.4 * FS), int(.1 * FS)
    c = np.concatenate([[0], np.cumsum(y)])
    p = np.array([(c[i + n] - c[i]) / n for i in range(0, len(y) - n, hop)])
    p = p[p > 10 ** -7]
    p = p[p > p.mean() / 10]
    return -0.691 + 10 * np.log10(p.mean())


def limited(x):
    """As main.c does it: the gain is down before the peak comes, and back slowly."""
    need = np.minimum(1, 0.98 / np.maximum(abs(x), 1e-9))
    r, hold, g = 1.0, 0, np.empty(len(x))
    for i, v in enumerate(need):
        if v <= r:
            r, hold = v, 240
        elif hold:
            hold -= 1
        else:
            r += (1 - r) / 3840
        g[i] = r
    c = np.cumsum(np.concatenate([np.ones(240), g]))
    s = (c[240:] - c[:-240]) / 240
    return np.concatenate([x[:-239] * s[239:], np.zeros(239)]), g


def save(path, x):
    with wave.open(str(path), "wb") as w:
        w.setnchannels(1), w.setsampwidth(2), w.setframerate(FS)
        w.writeframes((np.clip(x, -1, 1) * 32767).astype("<i2").tobytes())


if __name__ == "__main__":
    folder = Path(sys.argv[2])
    folder.mkdir(parents=True, exist_ok=True)
    one, words = chip()
    many = software()
    ways = [("as_it_is", None), ("chip", one[None]), ("software", many)]
    for name, s in ways:
        y = RAW + (0 if s is None else db(s))
        at = lambda hz: y[np.argmin(abs(F - hz))]
        print(f"{name:9} uneven {uneven(np.array([[1, 0, 0, 1, 0, 0.]]) if s is None else s):4.1f} dB;",
              " ".join(f"{hz}:{at(hz) - np.sum(WEIGHT * y) / WEIGHT.sum():+.1f}" for hz in (300, 500, 700, 1000, 1500, 2000, 3000, 5000, 8000, 12000)))
    most = []
    pieces, gains, pcm = [("voice", voice(sys.argv[1])), ("music", music()), ("interface", interface())], [], []
    for name, x in pieces:
        x = 0.98 * x / abs(x).max()
        went = [x if s is None else sosfilt(s, x) for _, s in ways]
        loud = [loudness(sosfilt(HEARD, w)) for w in went]
        # Whole before it goes to the codec too.
        room = [-20 * np.log10(max(abs(w).max(), 0.98 if way == "chip" else 0) / 0.98) for (way, _), w in zip(ways, went)]
        best = [a + b for a, b in zip(loud, room)]
        gains.append([10 ** ((min(best) - a) / 20) for a in loud])
        print(name, f"{len(x) / FS:.1f} s; the loudest each can be, dB against as it is:", [round(float(m - best[0]), 1) for m in best])
        # At the most: as it is, by software with room for its peaks, and by software with a limiter.
        full = 0.98 / abs(went[2]).max()
        held, g = limited(LIFT * went[2])
        most.append([1.0, full, LIFT])
        print("  at the most, dB against as it is:", [round(float(loudness(sosfilt(HEARD, w)) - loud[0]), 1) for w in (full * went[2], held)],
              f"; the limiter takes up to {-20 * np.log10(g.min()):.0f} dB, over 1 dB for {100 * np.mean(g < 0.89):.0f} % of it")
        pcm.append((x * 32767).astype("<i2"))
        for (way, _), w, g in zip(ways, went, gains[-1]):
            save(folder / f"{name}_{way}.wav", 0.7 * sosfilt(HEARD, g * w))
    x = np.concatenate(pcm)
    (folder / "sounds.pcm").write_bytes(x.tobytes())
    # Its second differences, the low bytes and then the high: half as long. run.py undoes it.
    d = np.diff(x.astype(int), 2, prepend=[0, 0]).astype("<i2").tobytes()
    (Path(__file__).parent / "sounds.xz").write_bytes(lzma.compress(d[::2] + d[1::2], preset=9))
    f = lambda v: f"{v:.8g}f" if "." in f"{v:.8g}" or "e" in f"{v:.8g}" else f"{v:.8g}.0f"
    out = ["// Made by sounds.py.", "#pragma once", "#include <stdint.h>",
           "// Samples of each piece in sounds.pcm.", f"static const int LONG[] = {{{', '.join(str(len(p)) for p in pcm)}}};",
           "// What makes it as loud: a piece, as it is, by the chip and by software.",
           "static const float GAIN[][3] = {%s};" % ", ".join("{%s}" % ", ".join(map(f, g)) for g in gains),
           "// The same at the most: as it is, by software, and by software before the limiter.",
           "static const float MOST[][3] = {%s};" % ", ".join("{%s}" % ", ".join(map(f, g)) for g in most),
           "// B0, B1, A1 for the registers 0x38, 0x3C and 0x40.",
           "static const uint32_t CHIP[] = {%s};" % ", ".join(f"0x{w:08x}" for w in words),
           "// b0, b1, b2, a1, a2 of each.",
           "static const float SOFT[][5] = {%s};" % ",\n    ".join("{%s}" % ", ".join(map(f, [*s[:3], *s[4:]])) for s in many)]
    (Path(__file__).parent / "main" / "sounds.h").write_text("\n".join(out) + "\n")
