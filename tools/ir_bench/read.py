#!/usr/bin/env python3
"""What the infrared bench heard: `python read.py bench.log`.

Of itself: at each carrier whether its frame came back, and how long a mark of
560 us was; and of how many cycles a mark has to be to be heard. Of the remote, round by
round: the protocol, the codes, the signals that came broken, how often they
came and how long their marks and spaces were. The last line of each code is
how a test or the window of Kode Emu plays it."""
import re
import sys
from collections import Counter, defaultdict
from statistics import median

ROUNDS = {"dark": "No remote", "white": "No remote, the glass white and at its brightest", "near": "Remote, near",
          "hold": "Remote, a key held", "far": "Remote, far", "lamp": "No remote, a strong light",
          "light": "Remote, a strong light"}


def near(us, of, by=0.25):
    return abs(us - of) <= max(of * by, 200)


def pulses(us, one, zero, bits):
    """@bits bits, each a mark and then a space of @one or @zero, first the least."""
    if len(us) < 2 * bits + 1:
        return None
    v = 0
    for i in range(bits):
        space = us[2 * i + 1]
        if not near(us[2 * i], 560) or not (near(space, one) or near(space, zero)):
            return None
        v |= (abs(space - one) < abs(space - zero)) << i
    return v


def halves(us, half):
    """The levels of a two-phase signal, half a bit each; None if it is not one."""
    out = []
    for i, t in enumerate(us):
        n = round(t / half)
        if n not in (1, 2, 3) or abs(t - n * half) > 0.3 * half:
            return None
        out += [1 - i % 2] * n
    return out


def protocol(us):
    """Its name and its code; the name ends in " broken" if only its start is right."""
    us = us[:-1] if len(us) % 2 == 0 else us  # the last space is the silence after it
    if len(us) < 2:
        return "noise", ""
    a, b, rest = us[0], us[1], us[2:]
    if near(a, 9000) and near(b, 2250) and len(rest) == 1:
        return "NEC repeat", ""
    for name, lead, space, bits in (("NEC", 9000, 4500, 32), ("Samsung", 4500, 4500, 32), ("JVC", 8400, 4200, 16)):
        if near(a, lead, 0.12) and near(b, space, 0.12) and (name != "JVC" or len(rest) == 33):
            v = pulses(rest, 1690, 560, bits)
            if v is None:
                return f"{name} broken", ""
            if name == "JVC":
                return name, f"0x{v:04x}"
            return name, f"0x{v & 0xffff:04x} 0x{v >> 16:04x}"
    if near(a, 3456, 0.12) and near(b, 1728, 0.12):
        v = pulses(rest, 1296, 432, 48)
        return ("Panasonic broken", "") if v is None else ("Panasonic", f"0x{v:012x}")
    if near(a, 2400, 0.12) and near(b, 600):
        marks = rest[::2]
        if len(marks) in (12, 15, 20) and all(near(m, 600) or near(m, 1200) for m in marks):
            return f"Sony of {len(marks)} bits", f"0x{sum((m > 900) << i for i, m in enumerate(marks)):x}"
        return "Sony broken", ""
    if near(a, 2666, 0.12) and near(b, 889):
        h = halves(rest, 444)
        return ("RC-6", "".join(map(str, h))) if h else ("RC-6 broken", "")
    h = halves(us, 889)
    if h and 23 <= len(h) <= 28:
        h = [0] + h + [0] * (len(h) % 2 == 0)
        bits = [h[i + 1] for i in range(0, len(h) - 1, 2)]
        if all(h[i] != h[i + 1] for i in range(0, len(h) - 1, 2)):
            return "RC-5", f"address {int(''.join(map(str, bits[3:8])), 2)} command {int(''.join(map(str, bits[8:14])), 2)}"
    return ("noise", "") if len(us) < 12 else ("of no protocol known here", "")


def spread(v):
    return f"{min(v)} to {max(v)}, half of them under {median(v):.0f}" if v else "none"


def main():
    own, rounds, starts = defaultdict(list), defaultdict(list), {}
    for line in open(sys.argv[1], errors="replace"):
        if m := re.search(r"BENCH own (\S+) (\d+)(?: at \d+)?: (?!event)(.*)", line):
            own[m[1], int(m[2])].append([] if m[3] == "nothing" else [int(t) for t in m[3].split()])
        elif m := re.search(r"BENCH round (\w+) at (\d+)", line):
            starts[m[1]] = int(m[2])
        elif m := re.search(r"BENCH (dark|white|near|hold|far|lamp|light) at (\d+):(.*)", line):
            rounds[m[1]].append((int(m[2]), [int(t) for t in m[3].split()]))

    print("What it hears of its own light")
    for (what, hz), heard in sorted(own.items(), key=lambda k: (k[0][0] != "nec", k[0][1], int(k[0][0].partition("=")[2] or 0))):
        for us in heard:
            marks = us[::2]
            if what == "nec":
                name, code = protocol(us)
                short = [t for t in marks[1:]]
                print(f"  {hz / 1000:4.0f} kHz  {name if us else 'nothing'} {code}  marks of 560 us: {spread(short)}")
            else:
                n = int(what.partition("=")[2])
                print(f"  {n:4} cycles, {n * 1000 // 38} us  heard {len(marks)} of 8: {spread(marks)}")

    for name, what in ROUNDS.items():
        if name not in starts:
            continue
        heard = rounds[name]
        print(f"\n{what}: {len(heard)} signals")
        kinds, raw, last = Counter(), {}, None
        parts, gaps = defaultdict(list), []
        for at, us in heard:
            k = protocol(us)
            kinds[k] += 1
            raw.setdefault(k, us)
            if last and k[0].startswith(("NEC", "Samsung")) and at - last < 200000:
                gaps.append((at - last) // 1000)
            last = at
            if k[0] in ("NEC", "Samsung"):
                parts["first mark"].append(us[0])
                parts["first space"].append(us[1])
                parts["marks of 560"] += us[2::2]
                for s in us[3:-1:2]:
                    parts["spaces of 560" if s < 1100 else "spaces of 1690"].append(s)
        for (k, code), n in kinds.most_common():
            print(f"  {n:4} x {k} {code}")
        for k, v in parts.items():
            print(f"       {k}: {spread(v)}")
        if gaps:
            print(f"       one after another, ms: {spread(gaps)}")
        for (k, code), us in raw.items():
            if k == "NEC":
                print(f"       in Kode Emu: nec {code}")
            elif len(us) >= 12 and "broken" not in k:
                print(f"       in Kode Emu: raw 38000 {' '.join(map(str, us[:-1]))}")


main()
