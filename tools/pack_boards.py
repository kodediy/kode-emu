#!/usr/bin/env python3
"""The boards' pictures as a Mac's graphics card reads them, for ui/dot.js.

A board has two of 2048 x 2048 in its model: 43 MB there once unpacked, for
what is a print in a few colours. In ASTC, 4 x 4, they take 11 and need no
unpacking. Beside the model, web/models/NAME.PICTURE.astc.gz: each size of it,
the biggest first, one after another. To be run again when a model changes.

    pip install pillow numpy astc-encoder-py
    python3 tools/pack_boards.py [NAME...]
"""
import gzip
import hashlib
import io
import json
import struct
import sys
from pathlib import Path

import astc_encoder as astc
import numpy as np
from PIL import Image

MODELS = Path(__file__).resolve().parent.parent / "web/models"
#: In three.js's ui/dot.js too: what is in a picture's name, and if it is of colours to be seen.
BOARDS = {"BOARD_SUBSTRATE_color": True, "BOARD_SUBSTRATE_metal": False}


def pictures(glb):
    data = glb.read_bytes()
    size = struct.unpack_from("<I", data, 12)[0]
    about, rest = json.loads(data[20:20 + size]), data[28 + size:]
    for i, image in enumerate(about.get("images", [])):
        view = about["bufferViews"][image["bufferView"]]
        at = view.get("byteOffset", 0)
        yield i, image["name"], Image.open(io.BytesIO(rest[at:at + view["byteLength"]]))


def light(a):
    a = a / 255
    return np.where(a <= 0.04045, a / 12.92, ((a + 0.055) / 1.055) ** 2.4)


def number(a):
    return 255 * np.where(a <= 0.0031308, a * 12.92, 1.055 * a ** (1 / 2.4) - 0.055)


def pack(image, seen):
    a = np.asarray(image.convert("RGB")).astype(float)
    a = light(a) if seen else a
    profile = astc.ASTCProfile.LDR_SRGB if seen else astc.ASTCProfile.LDR
    config = astc.ASTCConfig(profile, 4, 4, 1, 98)
    out = b""
    while True:
        rgb = np.clip(np.rint(number(a) if seen else a), 0, 255).astype(np.uint8)
        h, w = rgb.shape[:2]
        rgba = np.dstack([rgb, np.full((h, w), 255, np.uint8)])
        one = astc.ASTCImage(astc.ASTCType.U8, w, h, 1, rgba.tobytes())
        same = astc.ASTCSwizzle.from_str("RGBA")
        packed = astc.ASTCContext(config).compress(one, same)
        assert len(packed) == ((w + 3) // 4) * ((h + 3) // 4) * 16
        if not out:
            back = astc.ASTCImage(astc.ASTCType.U8, w, h)
            astc.ASTCContext(config).decompress(packed, back, same)
            off = np.abs(np.frombuffer(back.data, np.uint8).reshape(h, w, 4)[..., :3].astype(int) - rgb)
            print(f"   off by {off.mean():.3f} of 255, {np.percentile(off, 99.9):.0f} in one of a thousand")
        out += packed
        if w == 1:
            return out
        a = a.reshape(h // 2, 2, w // 2, 2, 3).mean((1, 3))


for glb in sorted(MODELS.glob("*.glb")):
    if sys.argv[1:] and glb.stem not in sys.argv[1:]:
        continue
    for i, name, image in pictures(glb):
        seen = next((s for n, s in BOARDS.items() if name.startswith(n)), None)
        if seen is None:
            continue
        print(glb.stem, name, image.size)
        to = MODELS / f"{glb.stem}.{i}.astc.gz"
        to.write_bytes(gzip.compress(pack(image, seen), 9, mtime=0))
        print("  ", to.name, to.stat().st_size // 1000, "kB")
        # Which model it is of: the tests go by it (crates/kode-emu/src/library.rs).
        record = MODELS / "from.json"
        known = json.loads(record.read_text())
        known[glb.stem]["astc"] = hashlib.sha256(glb.read_bytes()).hexdigest()[:16]
        record.write_text(json.dumps(known, indent=1, sort_keys=True) + "\n")
